//! Discovery and lifecycle management for a standalone mihomo core owned by Surge Pilot,
//! plus pre-import `mihomo -t` configuration validation.

use super::http::quiet_command;
use super::import::MihomoImportPlan;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

fn child_slot() -> &'static Mutex<Option<Child>> {
    static SLOT: OnceLock<Mutex<Option<Child>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// Path where Surge Pilot stores its own downloaded mihomo binary for `config_dir`.
pub fn managed_core_path(config_dir: &Path) -> PathBuf {
    let name = if cfg!(target_os = "windows") {
        "mihomo.exe"
    } else {
        "mihomo"
    };
    config_dir.join("core").join(name)
}

/// Finds a standalone mihomo executable for `-t` precheck and independent hosting.
pub fn find_core_binary() -> Option<PathBuf> {
    let saved = super::load_settings();
    if !saved.core_path.trim().is_empty() {
        let p = PathBuf::from(saved.core_path.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(raw) = std::env::var_os("MIHOMO_CORE_PATH") {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return Some(p);
        }
    }

    // Surge Pilot managed / bundled core locations take precedence over system-wide installs.
    let core_file = if cfg!(target_os = "windows") {
        "mihomo.exe"
    } else {
        "mihomo"
    };
    let mut candidates: Vec<PathBuf> = vec![managed_core_path(&saved.config_dir_path())];
    let default_managed = managed_core_path(&super::default_mihomo_config_dir());
    if !candidates.contains(&default_managed) {
        candidates.push(default_managed);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(exe_dir.join(core_file));
            candidates.push(exe_dir.join("core").join(core_file));
        }
    }
    for p in candidates {
        if p.is_file() {
            return Some(p);
        }
    }

    let exe_name = if cfg!(target_os = "windows") {
        "mihomo.exe"
    } else {
        "mihomo"
    };
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let p = dir.join(exe_name);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let local = PathBuf::from(local);
            let links = local.join("Microsoft/WinGet/Links");
            for name in ["mihomo.exe", "mihomo-windows-amd64.exe"] {
                let p = links.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
            let packages = local.join("Microsoft/WinGet/Packages");
            if let Ok(entries) = fs::read_dir(&packages) {
                let mut dirs: Vec<PathBuf> = entries
                    .filter_map(|e| e.ok().map(|x| x.path()))
                    .filter(|p| {
                        p.is_dir()
                            && p.file_name()
                                .and_then(|s| s.to_str())
                                .is_some_and(|n| n.starts_with("MetaCubeX.Mihomo"))
                    })
                    .collect();
                dirs.sort();
                for dir in dirs.into_iter().rev() {
                    for name in ["mihomo.exe", "mihomo-windows-amd64.exe"] {
                        let p = dir.join(name);
                        if p.is_file() {
                            return Some(p);
                        }
                    }
                    if let Ok(sub) = fs::read_dir(&dir) {
                        for e in sub.filter_map(|e| e.ok()).map(|e| e.path()) {
                            let is_exe = e
                                .file_name()
                                .and_then(|s| s.to_str())
                                .is_some_and(|n| n.to_ascii_lowercase().starts_with("mihomo") && n.ends_with(".exe"));
                            if is_exe && e.is_file() {
                                return Some(e);
                            }
                        }
                    }
                }
            }
        }
    }

    None
}

/// Rewrites local file provider paths in `plan.yaml_text` to point at staged copies under `stage_dir`.
fn stage_yaml_with_local_providers(plan: &MihomoImportPlan, stage_dir: &Path) -> String {
    let mut out = plan.yaml_text.clone();
    for (rel, _) in &plan.provider_files {
        let real_posix = plan.config_dir.join(rel).to_string_lossy().replace('\\', "/");
        let stage_posix = stage_dir.join(rel).to_string_lossy().replace('\\', "/");
        for quoted in [
            format!("'{}'", real_posix.replace('\'', "''")),
            format!("\"{real_posix}\""),
            real_posix.clone(),
        ] {
            if out.contains(&quoted) {
                let replacement = if quoted.starts_with('\'') {
                    format!("'{}'", stage_posix.replace('\'', "''"))
                } else if quoted.starts_with('"') {
                    format!("\"{stage_posix}\"")
                } else {
                    stage_posix.clone()
                };
                out = out.replace(&quoted, &replacement);
            }
        }
    }
    out
}

/// Runs `mihomo -t` on the staged configuration before touching live files.
/// The staging dir lives under `config_dir` (mihomo's `-d` home directory) rather than the
/// system Temp dir: mihomo resolves relative `./providers/...` paths against the staged
/// config file's directory and rejects provider paths outside home/SAFE_PATHS. Staging
/// inside `config_dir` keeps both relative resolution and absolute paths inside home.
/// Must NOT be called while holding `.lock` (spawns a child).
pub fn precheck_plan(plan: &MihomoImportPlan, core: &Path) -> Result<(), String> {
    fs::create_dir_all(&plan.config_dir).map_err(|e| format!("创建配置目录失败: {e}"))?;
    let stage = tempfile::Builder::new()
        .prefix(".precheck-")
        .tempdir_in(&plan.config_dir)
        .map_err(|e| format!("创建预检临时目录失败: {e}"))?;
    for (rel, content) in &plan.provider_files {
        let dest = stage.path().join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建预检 provider 目录失败: {e}"))?;
        }
        fs::write(&dest, content).map_err(|e| format!("写入预检 provider 失败: {e}"))?;
    }

    fs::create_dir_all(plan.config_dir.join("providers")).ok();
    fs::create_dir_all(plan.config_dir.join("rulesets")).ok();

    let staged_yaml = stage_yaml_with_local_providers(plan, stage.path());
    let staged_cfg = stage.path().join("config-precheck.yaml");
    fs::write(&staged_cfg, staged_yaml).map_err(|e| format!("写入预检配置失败: {e}"))?;

    let stdout_file = fs::File::create(stage.path().join("stdout.log"))
        .map_err(|e| format!("创建预检日志失败: {e}"))?;
    let stderr_file = fs::File::create(stage.path().join("stderr.log"))
        .map_err(|e| format!("创建预检日志失败: {e}"))?;

    let mut child = quiet_command(&core.to_string_lossy())
        .arg("-t")
        .arg("-d")
        .arg(&plan.config_dir)
        .arg("-f")
        .arg(&staged_cfg)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file))
        .spawn()
        .map_err(|e| format!("启动 mihomo -t 预检失败（{}）: {e}", core.display()))?;

    let deadline = Instant::now() + Duration::from_secs(120);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("配置预检超时（120 秒，通常是远程规则集/GeoIP 下载过慢），未修改现有配置".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("等待预检进程失败: {e}"));
            }
        }
    };

    let out_text = fs::read_to_string(stage.path().join("stdout.log")).unwrap_or_default();
    let err_text = fs::read_to_string(stage.path().join("stderr.log")).unwrap_or_default();
    let combined = format!("{out_text}\n{err_text}");
    if status.success() {
        return Ok(());
    }
    Err(build_precheck_error(&combined, &plan.warnings))
}

fn build_precheck_error(raw: &str, warnings: &[String]) -> String {
    let mut msg = format!(
        "mihomo 内核预检未通过（已拦截，未修改任何文件）：\n{}",
        format_precheck_output(raw)
    );
    let failed_includes: Vec<&str> = warnings
        .iter()
        .map(String::as_str)
        .filter(|w| w.contains("远程 #!include") && w.contains("无法展开"))
        .collect();
    if !failed_includes.is_empty() {
        msg.push_str("\n以下远程 #!include 未展开（缺失的节点/策略组可能来自这些引用）：\n");
        for w in failed_includes.into_iter().take(5) {
            msg.push_str("- ");
            msg.push_str(w);
            msg.push('\n');
        }
    }
    msg
}

fn format_precheck_output(raw: &str) -> String {
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.contains("level=info") && !l.contains("level=warning"))
        .collect();
    let chosen: Vec<&str> = if lines.is_empty() {
        raw.lines().map(str::trim).filter(|l| !l.is_empty()).rev().take(12).collect::<Vec<_>>().into_iter().rev().collect()
    } else {
        lines.into_iter().rev().take(15).collect::<Vec<_>>().into_iter().rev().collect()
    };
    chosen.join("\n")
}

fn pid_file_for(config_dir: &Path) -> PathBuf {
    config_dir.join(".surge-pilot-core.pid")
}

fn tail_file(path: &Path, max_lines: usize) -> String {
    let text = fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().rev().take(max_lines).collect();
    lines.into_iter().rev().collect::<Vec<_>>().join("\n")
}

/// Starts a standalone mihomo process for `config_path` (outside `.lock`) and waits for
/// its External Controller API to become reachable.
pub fn start_independent_core(config_path: &Path) -> Result<String, String> {
    let core = match find_core_binary() {
        Some(p) => p,
        None => download_official_core(
            config_path
                .parent()
                .unwrap_or_else(|| Path::new(".")),
        )
        .map_err(|e| {
            format!(
                "未找到 mihomo 内核，且自动从官方仓库下载失败：{e}\n也可手动 winget install --id MetaCubeX.Mihomo 安装后重试。"
            )
        })?,
    };
    let config_dir = config_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    crate::platform::create_private_dir(&config_dir, true)
        .map_err(|e| format!("创建配置目录失败: {e}"))?;
    if !config_path.is_file() {
        return Err(format!(
            "目标配置文件不存在（{}），请先导入配置",
            config_path.display()
        ));
    }

    // If we already own a running child for this process, avoid spawning a duplicate.
    {
        let mut slot = child_slot().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = slot.as_mut() {
            if matches!(existing.try_wait(), Ok(None)) {
                if super::is_api_reachable() {
                    return Ok(format!("独立 mihomo 内核已在运行 (PID {})", existing.id()));
                }
            } else {
                *slot = None;
            }
        }
    }

    // Adopt an already-running mihomo that belongs to our PID file and serves our API.
    if super::is_api_reachable() {
        if let Ok(raw) = fs::read_to_string(pid_file_for(&config_dir)) {
            if let Ok(pid) = raw.trim().parse::<u32>() {
                if pid_is_mihomo(pid) {
                    return Ok(format!("独立 mihomo 内核已在运行 (PID {pid})，External Controller 已就绪"));
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let yaml_text = fs::read_to_string(config_path).unwrap_or_default();
        if super::autostart::yaml_tun_enabled(&yaml_text) && !super::autostart::is_elevated() {
            return start_independent_core_elevated(
                &core,
                &config_dir,
                config_path,
                &log_file_name(&config_dir),
            );
        }
    }

    let log_path = log_file_name(&config_dir);
    let out = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| format!("打开内核日志失败: {e}"))?;
    let err = out
        .try_clone()
        .map_err(|e| format!("克隆内核日志句柄失败: {e}"))?;
    if let Ok(mut f) = fs::OpenOptions::new().append(true).open(&log_path) {
        let _ = writeln!(f, "\n--- Surge Pilot starting mihomo {} ---", chrono_lite_now());
    }

    let mut child = quiet_command(&core.to_string_lossy())
        .arg("-d")
        .arg(&config_dir)
        .arg("-f")
        .arg(config_path)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
        .map_err(|e| format!("启动 mihomo 内核失败: {e}"))?;
    let pid = child.id();
    fs::write(pid_file_for(&config_dir), pid.to_string()).ok();

    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        if super::is_api_reachable() {
            *child_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
            return Ok(format!("已启动独立 mihomo 内核 (PID {pid})，External Controller 已就绪"));
        }
        if let Ok(Some(status)) = child.try_wait() {
            let tail = tail_file(&log_path, 25);
            return Err(format!(
                "mihomo 内核启动后退出（{status}）。日志尾部：\n{tail}"
            ));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let tail = tail_file(&log_path, 25);
            return Err(format!(
                "等待 mihomo External Controller 就绪超时（45 秒）。日志尾部：\n{tail}"
            ));
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

fn chrono_lite_now() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().to_string())
        .unwrap_or_default()
}

#[cfg(any(target_os = "windows", test))]
fn normalized_dir_key(path: &Path) -> String {
    let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut s = abs.to_string_lossy().replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_string();
    }
    while s.ends_with('\\') && s.len() > 3 {
        s.pop();
    }
    if cfg!(target_os = "windows") {
        s = s.to_ascii_lowercase();
    }
    s
}

/// True when `cmd` launches mihomo against our exact `config_dir` (`-d "<dir>"` or path mention).
#[cfg(any(target_os = "windows", test))]
fn command_uses_config_dir(cmd: &str, config_dir: &Path) -> bool {
    let key = normalized_dir_key(config_dir);
    if key.len() < 5 || cmd.trim().is_empty() {
        return false;
    }
    let (norm_cmd, norm_key) = if cfg!(target_os = "windows") {
        (cmd.replace('/', "\\").to_ascii_lowercase(), key)
    } else {
        (
            cmd.replace('\\', "/"),
            key.replace('\\', "/").trim_end_matches('/').to_string(),
        )
    };
    norm_cmd.contains(&norm_key)
}

#[cfg(any(target_os = "windows", test))]
fn is_mihomo_name(name_or_cmd: &str) -> bool {
    let lower = name_or_cmd.to_ascii_lowercase();
    lower.contains("mihomo") && !lower.contains("flclash")
}

/// Returns PIDs of mihomo processes belonging to this Surge Pilot instance only:
/// our live child handle, our PID file, or mihomo processes launched against `config_dir`.
/// Never returns FlClash / Clash Verge cores.
fn independent_core_pids(config_dir: &Path) -> Vec<u32> {
    let mut pids: Vec<u32> = Vec::new();
    {
        let mut slot = child_slot().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(child) = slot.as_mut() {
            if let Ok(None) = child.try_wait() {
                pids.push(child.id());
            }
        }
    }
    if let Ok(raw) = fs::read_to_string(pid_file_for(config_dir)) {
        if let Ok(pid) = raw.trim().parse::<u32>() {
            if pid != std::process::id() && !pids.contains(&pid) && pid_is_mihomo(pid) {
                pids.push(pid);
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let script = "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; \
            Get-CimInstance Win32_Process -Filter \"Name like '%mihomo%'\" -ErrorAction SilentlyContinue | \
            ForEach-Object { \"$($_.ProcessId)`t$($_.CommandLine)\" }";
        if let Ok(out) = quiet_command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let Some((pid_s, cmd)) = line.trim_end_matches('\r').split_once('\t') else {
                    continue;
                };
                let Ok(pid) = pid_s.trim().parse::<u32>() else {
                    continue;
                };
                if pid == std::process::id() || pids.contains(&pid) || !is_mihomo_name(cmd) {
                    continue;
                }
                if command_uses_config_dir(cmd, config_dir) && pid_is_mihomo(pid) {
                    pids.push(pid);
                }
            }
        }
    }

    pids
}

/// Fast local check whether an independent mihomo for `config_dir` is currently running.
pub fn independent_core_running(config_dir: &Path) -> bool {
    !independent_core_pids(config_dir).is_empty()
}

/// Stops ONLY a mihomo core belonging to Surge Pilot (tracked child, our PID file, or mihomo
/// launched against `config_dir`, with an image-name check). Never touches FlClash cores.
pub fn stop_independent_core(config_dir: &Path) -> Result<String, String> {
    let mut stopped_any = false;
    {
        let mut slot = child_slot().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut child) = slot.take() {
            if matches!(child.try_wait(), Ok(None)) {
                child.kill().map_err(|e| format!("停止独立 mihomo 失败: {e}"))?;
                child.wait().ok();
                stopped_any = true;
            }
        }
    }

    for pid in independent_core_pids(config_dir) {
        if pid_is_mihomo(pid) && stop_pid(pid).is_ok() {
            stopped_any = true;
        }
    }
    fs::remove_file(pid_file_for(config_dir)).ok();

    if stopped_any {
        Ok("已停止 Surge Pilot 托管的独立 mihomo 内核".to_string())
    } else {
        Ok("当前没有正在运行的托管内核".to_string())
    }
}

pub fn restart_independent_core(config_path: &Path) -> Result<String, String> {
    if let Some(dir) = config_path.parent() {
        stop_independent_core(dir)?;
        std::thread::sleep(Duration::from_millis(800));
    }
    start_independent_core(config_path)
}

fn pid_is_mihomo(pid: u32) -> bool {
    #[cfg(target_os = "windows")]
    {
        let out = quiet_command("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output();
        if let Ok(o) = out {
            let s = String::from_utf8_lossy(&o.stdout).to_ascii_lowercase();
            return s.contains("mihomo") && !s.contains("flclash");
        }
        false
    }
    #[cfg(not(target_os = "windows"))]
    {
        let out = quiet_command("ps").args(["-p", &pid.to_string(), "-o", "comm="]).output();
        if let Ok(o) = out {
            let s = String::from_utf8_lossy(&o.stdout).to_ascii_lowercase();
            return s.contains("mihomo") && !s.contains("flclash");
        }
        false
    }
}

fn stop_pid(pid: u32) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let _ = quiet_command("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .output();
        // If mihomo runs elevated (e.g. TUN mode), normal taskkill fails with access denied.
        std::thread::sleep(Duration::from_millis(300));
        if pid_is_mihomo(pid) {
            let script = format!(
                "Stop-Process -Id {pid} -Force -ErrorAction Stop"
            );
            super::autostart::run_one_shot_task_ps(&script, true).map_err(|e| {
                format!("停止管理员权限运行的 mihomo (PID {pid}) 失败：{e}")
            })?;
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = quiet_command("kill").args(["-9", &pid.to_string()]).output();
    }
    Ok(())
}

fn log_file_name(config_dir: &Path) -> PathBuf {
    config_dir.join("mihomo-core.log")
}

#[cfg(target_os = "windows")]
fn start_independent_core_elevated(
    core: &Path,
    config_dir: &Path,
    config_path: &Path,
    log_path: &Path,
) -> Result<String, String> {
    let launch_result = config_dir.join(".elevated-launch-result.txt");
    let _ = fs::remove_file(&launch_result);
    let ps_arg = format!(
        "@('-d','{}','-f','{}')",
        ps_single(&config_dir.to_string_lossy()),
        ps_single(&config_path.to_string_lossy())
    );
    let outer_script = format!(
        "$ErrorActionPreference='Stop'; $r = '{}'; try {{ $p = Start-Process -FilePath '{}' -ArgumentList {} -WorkingDirectory '{}' -Verb RunAs -WindowStyle Hidden -PassThru; ('PID:' + $p.Id) | Out-File -FilePath $r -Encoding ascii }} catch {{ ('ERR: ' + $_.Exception.Message) | Out-File -FilePath $r -Encoding utf8 }}",
        ps_single(&launch_result.to_string_lossy()),
        ps_single(&core.to_string_lossy()),
        ps_arg,
        ps_single(&config_dir.to_string_lossy())
    );
    super::autostart::run_outer_ps(&outer_script, Duration::from_secs(120))?;

    let raw = fs::read_to_string(&launch_result)
        .map_err(|e| format!("提权启动 mihomo 未返回结果（可能取消了 UAC 提权）: {e}"))?;
    let _ = fs::remove_file(&launch_result);
    let text = raw.trim_start_matches('\u{feff}').trim().to_string();
    let pid: u32 = text
        .strip_prefix("PID:")
        .and_then(|s| s.trim().parse().ok())
        .ok_or_else(|| format!("提权启动 mihomo 失败：{}（开启 TUN 需要管理员权限）", text))?;
    fs::write(pid_file_for(config_dir), pid.to_string()).ok();

    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        if super::is_api_reachable() {
            return Ok(format!(
                "已以管理员权限启动带 TUN 的独立 mihomo 内核 (PID {pid})，External Controller 已就绪"
            ));
        }
        if !pid_is_mihomo(pid) {
            let tail = tail_file(log_path, 25);
            return Err(format!(
                "提权启动的 mihomo 内核启动后退出（PID {pid}）。若配置文件开启了 TUN，请确认配置有效。\n日志尾部：\n{tail}"
            ));
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "等待带 TUN 的 mihomo External Controller 就绪超时（45 秒，PID {pid}）。日志尾部：\n{}",
                tail_file(log_path, 25)
            ));
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

#[cfg(target_os = "windows")]
fn ps_single(s: &str) -> String {
    s.replace('\'', "''")
}

/// Downloads the official mihomo release zip into `<config_dir>/core/` and records it in settings.
pub fn download_official_core(config_dir: &Path) -> Result<PathBuf, String> {
    let (asset_prefix_os, arch) = host_release_target()
        .ok_or_else(|| "当前系统/架构暂不支持自动下载官方 mihomo 内核".to_string())?;
    fs::create_dir_all(config_dir.join("core")).map_err(|e| format!("创建内核目录失败: {e}"))?;

    let api_url = "https://api.github.com/repos/MetaCubeX/mihomo/releases/latest";
    let meta_out = quiet_command(crate::platform::curl_bin())
        .args([
            "-sS",
            "-L",
            "--fail",
            "--proto",
            "=http,https",
            "--proto-redir",
            "=http,https",
            "--max-time",
            "30",
            "-A",
            "Surge-Pilot",
            "-H",
            "Accept: application/vnd.github+json",
            api_url,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("请求 mihomo 官方版本信息失败: {e}"))?;
    if !meta_out.status.success() {
        let err = String::from_utf8_lossy(&meta_out.stderr);
        return Err(format!("获取 mihomo 最新版本信息失败（请检查网络/GitHub 访问）：{err}"));
    }
    let json: serde_json::Value = serde_json::from_slice(&meta_out.stdout)
        .map_err(|e| format!("解析 mihomo 版本信息失败: {e}"))?;
    let assets = json
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or("mihomo Release 返回中没有 assets 列表")?;
    let asset_names: Vec<String> = assets
        .iter()
        .filter_map(|a| a.get("name").and_then(|n| n.as_str()).map(str::to_string))
        .collect();
    let chosen_name = pick_mihomo_zip_asset_name(&asset_names, asset_prefix_os, arch)
        .ok_or_else(|| format!("在 mihomo 官方最新 Release 中未找到匹配 {asset_prefix_os}-{arch} 的压缩包"))?;
    let download_url = assets
        .iter()
        .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(chosen_name.as_str()))
        .and_then(|a| a.get("browser_download_url").and_then(|u| u.as_str()))
        .filter(|u| u.starts_with("https://github.com/"))
        .ok_or_else(|| "官方下载地址校验未通过".to_string())?;

    let stamp = chrono_lite_now();
    let tmp_zip = config_dir
        .join("core")
        .join(format!(".mihomo-download-{stamp}.zip"));
    let dl_out = quiet_command(crate::platform::curl_bin())
        .args([
            "-sS",
            "-L",
            "--fail",
            "--retry",
            "2",
            "--proto",
            "=http,https",
            "--proto-redir",
            "=http,https",
            "--max-time",
            "300",
            "-A",
            "Surge-Pilot",
            "-o",
            &tmp_zip.to_string_lossy(),
            download_url,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("下载 mihomo 内核压缩包失败: {e}"))?;
    if !dl_out.status.success() {
        let _ = fs::remove_file(&tmp_zip);
        let err = String::from_utf8_lossy(&dl_out.stderr);
        return Err(format!("下载 mihomo 内核压缩包失败：{err}"));
    }

    let target = extract_core_from_zip(&tmp_zip, &config_dir.join("core"))?;
    let _ = fs::remove_file(&tmp_zip);

    let mut settings = super::load_settings();
    settings.core_path = target.to_string_lossy().into_owned();
    super::save_settings(&settings).map_err(|e| format!("保存内核路径到设置失败: {e}"))?;
    Ok(target)
}

fn host_release_target() -> Option<(&'static str, &'static str)> {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "386",
        _ => return None,
    };
    let os = match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "darwin",
        "linux" => "linux",
        _ => return None,
    };
    Some((os, arch))
}

/// Picks the official mihomo zip asset name for `<os>-<arch>`, preferring the
/// `compatible` build on amd64 for broader CPU compatibility.
fn pick_mihomo_zip_asset_name(names: &[String], os: &str, arch: &str) -> Option<String> {
    let base = format!("mihomo-{os}-{arch}");
    let mut regular: Option<&str> = None;
    let mut compatible: Option<&str> = None;
    for n in names {
        let lower = n.to_ascii_lowercase();
        if !lower.ends_with(".zip") || !lower.starts_with(&base) {
            continue;
        }
        let stem = lower.strip_suffix(".zip").unwrap_or(&lower);
        let rest = &stem[base.len()..];
        if rest.starts_with("-compatible-") {
            if compatible.is_none() {
                compatible = Some(n.as_str());
            }
        } else if rest.strip_prefix("-v").is_some_and(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.')) {
            if regular.is_none() {
                regular = Some(n.as_str());
            }
        }
    }
    compatible.or(regular).map(str::to_string)
}

fn extract_core_from_zip(zip_path: &Path, core_dir: &Path) -> Result<PathBuf, String> {
    let file = fs::File::open(zip_path).map_err(|e| format!("打开下载的内核压缩包失败: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("解压 mihomo 压缩包失败: {e}"))?;
    let mut chosen: Option<usize> = None;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩包条目失败: {e}"))?;
        if !entry.is_file() {
            continue;
        }
        let Ok(entry_name) = entry.name() else { continue; };
        let Some(base) = Path::new(entry_name.as_ref()).file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = base.to_ascii_lowercase();
        if cfg!(target_os = "windows") {
            if lower.starts_with("mihomo") && lower.ends_with(".exe") {
                chosen = Some(i);
                break;
            }
        } else if lower.starts_with("mihomo") {
            chosen = Some(i);
            break;
        }
    }
    let idx = chosen.ok_or("压缩包内未找到 mihomo 可执行文件")?;
    let mut entry = archive
        .by_index(idx)
        .map_err(|e| format!("读取内核条目失败: {e}"))?;
    let mut bytes = Vec::new();
    std::io::copy(&mut entry, &mut bytes)
        .map_err(|e| format!("解压 mihomo 可执行文件失败: {e}"))?;
    let primary = managed_core_path(core_dir.parent().unwrap_or(core_dir));
    let alt = core_dir.join(format!("mihomo-{}.exe", chrono_lite_now()));
    if write_new_file(&primary, &bytes).is_ok() {
        Ok(primary)
    } else {
        write_new_file(&alt, &bytes)?;
        Ok(alt)
    }
}

fn write_new_file(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = dest.with_extension("part");
    let _ = fs::remove_file(&tmp);
    {
        let mut f = fs::File::create(&tmp).map_err(|e| format!("创建内核文件失败: {e}"))?;
        f.write_all(bytes).map_err(|e| format!("写入内核文件失败: {e}"))?;
        f.sync_all().ok();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755));
    }
    if dest.exists() {
        fs::remove_file(dest).map_err(|e| format!("替换旧内核失败（内核可能正在运行）: {e}"))?;
    }
    fs::rename(&tmp, dest).map_err(|e| format!("移动内核到目标路径失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn pick_mihomo_zip_asset_prefers_compatible_amd64() {
        let names: Vec<String> = vec![
            "mihomo-linux-amd64-v1.19.0.zip",
            "mihomo-windows-amd64-v1.19.0.zip",
            "mihomo-windows-amd64-compatible-v1.19.0.zip",
            "mihomo-windows-arm64-v1.19.0.zip",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(
            pick_mihomo_zip_asset_name(&names, "windows", "amd64").as_deref(),
            Some("mihomo-windows-amd64-compatible-v1.19.0.zip")
        );
        let no_compat: Vec<String> = vec!["mihomo-windows-amd64-v1.19.0.zip".to_string()];
        assert_eq!(
            pick_mihomo_zip_asset_name(&no_compat, "windows", "amd64").as_deref(),
            Some("mihomo-windows-amd64-v1.19.0.zip")
        );
        assert_eq!(pick_mihomo_zip_asset_name(&names, "windows", "arm64").as_deref(), Some("mihomo-windows-arm64-v1.19.0.zip"));
    }

    #[test]
    fn command_uses_config_dir_matches_only_own_dir_and_rejects_flclash() {
        let dir = PathBuf::from("C:\\Users\\test\\AppData\\Roaming\\Surge Pilot\\mihomo");
        let key = normalized_dir_key(&dir);
        if key.len() < 5 {
            return;
        }
        let own_cmd = format!("\"C:\\mihomo\\mihomo.exe\" -d \"{key}\" -f \"{key}\\config.yaml\"");
        assert!(command_uses_config_dir(&own_cmd, &dir));
        assert!(!is_mihomo_name("C:\\FlClash\\mihomo-windows-amd64.exe"));
        assert!(is_mihomo_name("C:\\mihomo\\mihomo-windows-amd64.exe"));
        let other_cmd = "\"C:\\FlClash\\mihomo.exe\" -d \"C:\\other\\core\" -f \"C:\\other\\core\\config.yaml\"";
        assert!(!command_uses_config_dir(other_cmd, &dir));
        assert!(!command_uses_config_dir("", &dir));
    }

    #[test]
    fn extract_core_from_zip_writes_mihomo_exe() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_dir = dir.path().join("mihomo");
        let core_dir = cfg_dir.join("core");
        fs::create_dir_all(&core_dir).unwrap();
        let zip_path = dir.path().join("pkg.zip");
        {
            let f = fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("readme.txt", opts).unwrap();
            zw.write_all(b"not exe").unwrap();
            zw.start_file("mihomo-windows-amd64.exe", opts).unwrap();
            zw.write_all(b"MZ-fake-mihomo").unwrap();
            zw.finish().unwrap();
        }
        let out = extract_core_from_zip(&zip_path, &core_dir).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"MZ-fake-mihomo");
    }

    #[test]
    fn precheck_error_includes_failed_remote_include_context() {
        let raw = "level=error msg=\"rules[1] proxy [Proxy] not found\"\n";
        let warnings = vec![
            "远程 #!include（host/path）无法展开：远程引用返回 HTTP 404；对应 [Proxy Group] 部分已跳过".to_string(),
            "已联网拉取并内联展开远程 #!include（other → rule）".to_string(),
        ];
        let err = build_precheck_error(raw, &warnings);
        assert!(err.contains("proxy [Proxy] not found"), "{err}");
        assert!(err.contains("host/path"), "{err}");
        assert!(!err.contains("other → rule"), "successful expansion should not be listed: {err}");
        let plain = build_precheck_error(raw, &[]);
        assert!(!plain.contains("以下远程"), "{plain}");
    }

    #[test]
    fn staged_yaml_points_local_providers_at_stage_dir() {
        let cfg_dir = PathBuf::from("C:/mihomo");
        let stage_dir = PathBuf::from("C:/temp/stage");
        let plan = MihomoImportPlan {
            source_name: "t.zip".into(),
            kind_label: "test".into(),
            profile_name: "Main".into(),
            target_path: cfg_dir.join("config.yaml"),
            config_dir: cfg_dir.clone(),
            yaml_text: format!(
                "proxy-providers:\n  local:\n    type: file\n    path: '{}'\n  remote:\n    type: http\n    path: '{}'\n",
                cfg_dir.join("providers/local-policy-0.yaml").to_string_lossy().replace('\\', "/"),
                cfg_dir.join("providers/main.yaml").to_string_lossy().replace('\\', "/")
            ),
            provider_files: vec![("providers/local-policy-0.yaml".into(), "proxies: []\n".into())],
            policy_group_selections: BTreeMap::new(),
            available_profiles: Vec::new(),
            stats_lines: Vec::new(),
            warnings: Vec::new(),
            source_path: PathBuf::from("t.zip"),
        };
        let staged = stage_yaml_with_local_providers(&plan, &stage_dir);
        assert!(staged.contains("C:/temp/stage/providers/local-policy-0.yaml"));
        assert!(staged.contains("C:/mihomo/providers/main.yaml"));
    }

    #[test]
    fn real_mihomo_precheck_accepts_valid_and_rejects_broken_yaml() {
        let Some(core) = find_core_binary() else {
            eprintln!("mihomo core not installed; skipping real precheck test");
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let cfg_dir = tmp.path().join("mihomo");
        let base = MihomoImportPlan {
            source_name: "t.yaml".into(),
            kind_label: "test".into(),
            profile_name: "t".into(),
            target_path: cfg_dir.join("config.yaml"),
            config_dir: cfg_dir.clone(),
            yaml_text: "mixed-port: 17891\nmode: rule\nexternal-controller: 127.0.0.1:19098\nrules:\n  - MATCH,DIRECT\n".into(),
            provider_files: Vec::new(),
            policy_group_selections: BTreeMap::new(),
            available_profiles: Vec::new(),
            stats_lines: Vec::new(),
            warnings: Vec::new(),
            source_path: tmp.path().join("t.yaml"),
        };
        precheck_plan(&base, &core).expect("valid minimal mihomo config must pass -t");

        let mut bad = base.clone();
        bad.yaml_text = "mixed-port: 17891\nrules:\n  - TOTALLY-UNKNOWN-RULE-KIND,foo,DIRECT\n".into();
        let err = precheck_plan(&bad, &core).unwrap_err();
        assert!(err.contains("预检未通过"), "unexpected error: {err}");
        assert!(!base.target_path.exists(), "precheck must not write live config");
    }

    #[test]
    fn real_mihomo_precheck_accepts_relative_local_file_provider() {
        let Some(core) = find_core_binary() else {
            eprintln!("mihomo core not installed; skipping real precheck test");
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let cfg_dir = tmp.path().join("mihomo");
        // Mirrors convert.rs: relative ./providers/<file>.yaml inside yaml_text, staged
        // provider written from provider_files. Previously staged in system Temp, which
        // mihomo rejected as "path is not subpath of home directory or SAFE_PATHS".
        let yaml = "mixed-port: 17892\nmode: rule\nexternal-controller: 127.0.0.1:19099\n\
            proxy-providers:\n  local:\n    type: file\n    path: ./providers/local-policy-0.yaml\n\
            proxy-groups:\n  - name: G\n    type: select\n    use:\n      - local\n\
            rules:\n  - MATCH,G\n";
        let provider_yaml = "proxies:\n  - name: p1\n    type: http\n    server: 127.0.0.1\n    port: 18080\n";
        let plan = MihomoImportPlan {
            source_name: "t.zip".into(),
            kind_label: "test".into(),
            profile_name: "Main".into(),
            target_path: cfg_dir.join("config.yaml"),
            config_dir: cfg_dir.clone(),
            yaml_text: yaml.into(),
            provider_files: vec![("providers/local-policy-0.yaml".into(), provider_yaml.into())],
            policy_group_selections: BTreeMap::new(),
            available_profiles: Vec::new(),
            stats_lines: Vec::new(),
            warnings: Vec::new(),
            source_path: tmp.path().join("t.zip"),
        };
        precheck_plan(&plan, &core).expect("relative local file provider must pass -t precheck");
        assert!(!plan.target_path.exists(), "precheck must not write live config.yaml");
        let leftovers: Vec<_> = fs::read_dir(&cfg_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".precheck-"))
            .collect();
        assert!(leftovers.is_empty(), "staging dir must be cleaned up: {leftovers:?}");
        assert!(
            !cfg_dir.join("providers/local-policy-0.yaml").exists(),
            "precheck must not write live provider files"
        );
    }
}
