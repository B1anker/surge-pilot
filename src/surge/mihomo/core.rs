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
    let core = find_core_binary().ok_or_else(|| {
        "未找到 mihomo 内核可执行文件（可在「mihomo 内核」面板指定路径，或用 winget install --id MetaCubeX.Mihomo 安装）".to_string()
    })?;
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

    let log_path = config_dir.join("mihomo-core.log");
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

/// Stops ONLY a mihomo core previously launched by Surge Pilot (tracked child handle or
/// our PID file with an image-name check). Never touches FlClash or unrelated processes.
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

    let pid_file = pid_file_for(config_dir);
    if let Ok(raw) = fs::read_to_string(&pid_file) {
        if let Ok(pid) = raw.trim().parse::<u32>() {
            if pid_is_mihomo(pid) {
                let _ = stop_pid(pid);
                stopped_any = true;
            }
        }
        fs::remove_file(&pid_file).ok();
    }

    if stopped_any {
        Ok("已停止 Surge Pilot 托管的独立 mihomo 内核".to_string())
    } else {
        Ok("当前没有由 Surge Pilot 启动的独立 mihomo 进程在运行".to_string())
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
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = quiet_command("kill").args(["-9", &pid.to_string()]).output();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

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
