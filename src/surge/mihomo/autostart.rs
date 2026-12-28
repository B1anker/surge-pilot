//! Windows Task Scheduler autostart for a standalone mihomo core (with TUN support).
//! All paths are generated dynamically from the caller's machine — nothing is hardcoded.

use std::path::Path;
use std::time::Duration;

pub const TUN_AUTOSTART_TASK_NAME: &str = "SurgePilot-Mihomo-TUN";

fn clean_win_arg(p: &Path) -> String {
    p.to_string_lossy().replace('"', "").trim().to_string()
}

fn escape_ps_single(s: &str) -> String {
    s.replace('\'', "''")
}

/// Hidden `.cmd` wrapper that runs mihomo with the given home/config and appends stdout/stderr to log.
pub fn render_tun_runner_cmd(
    core: &Path,
    config_dir: &Path,
    config_file: &Path,
    log_file: &Path,
) -> String {
    format!(
        "@echo off\r\n\"{}\" -d \"{}\" -f \"{}\" >> \"{}\" 2>&1\r\n",
        clean_win_arg(core),
        clean_win_arg(config_dir),
        clean_win_arg(config_file),
        clean_win_arg(log_file)
    )
}

/// VBS launcher executed via `wscript.exe //B` so no console window ever appears at logon.
pub fn render_tun_runner_vbs(cmd_path: &Path, work_dir: &Path) -> String {
    let cmd = escape_vbs(&clean_win_arg(cmd_path));
    let dir = escape_vbs(&clean_win_arg(work_dir));
    format!(
        "Set sh = CreateObject(\"WScript.Shell\")\r\nq = Chr(34)\r\nsh.CurrentDirectory = \"{dir}\"\r\nsh.Run \"cmd.exe /c \" & q & \"{cmd}\" & q, 0, False\r\n"
    )
}

fn escape_vbs(s: &str) -> String {
    s.replace('"', "\"\"")
}

/// PowerShell snippet executed via `-EncodedCommand` (avoids script file ExecutionPolicy prompts
/// without passing `-ExecutionPolicy Bypass`).
pub fn render_task_action_ps(enable: bool, user: &str, vbs_path: &Path, work_dir: &Path, result_file: &Path) -> String {
    let task = TUN_AUTOSTART_TASK_NAME;
    let result = escape_ps_single(&clean_win_arg(result_file));
    if !enable {
        return format!(
            "$ErrorActionPreference='Stop'; try {{ if (Get-ScheduledTask -TaskName '{task}' -ErrorAction SilentlyContinue) {{ Unregister-ScheduledTask -TaskName '{task}' -Confirm:$false -ErrorAction Stop }}; Start-Sleep -Milliseconds 300; if (Get-ScheduledTask -TaskName '{task}' -ErrorAction SilentlyContinue) {{ throw 'Scheduled task still exists after unregister' }}; 'OK' | Out-File -FilePath '{result}' -Encoding utf8; exit 0 }} catch {{ ('ERR: ' + $_.Exception.Message) | Out-File -FilePath '{result}' -Encoding utf8; exit 1 }}"
        );
    }
    let vbs = escape_ps_single(&clean_win_arg(vbs_path));
    let wd = escape_ps_single(&clean_win_arg(work_dir));
    let user_esc = escape_ps_single(user);
    format!(
        "$ErrorActionPreference='Stop'; try {{ $a = New-ScheduledTaskAction -Execute 'wscript.exe' -Argument '//B \"{vbs}\"' -WorkingDirectory '{wd}'; $t = New-ScheduledTaskTrigger -AtLogOn -User '{user_esc}'; $p = New-ScheduledTaskPrincipal -UserId '{user_esc}' -LogonType Interactive -RunLevel Highest; $s = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Seconds 0) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1) -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew; Register-ScheduledTask -TaskName '{task}' -Action $a -Trigger $t -Principal $p -Settings $s -Description 'Surge Pilot standalone mihomo (TUN autostart)' -Force | Out-Null; 'OK' | Out-File -FilePath '{result}' -Encoding utf8; exit 0 }} catch {{ ('ERR: ' + $_.Exception.Message) | Out-File -FilePath '{result}' -Encoding utf8; exit 1 }}"
    )
}

/// Base64 of UTF-16LE bytes for PowerShell `-EncodedCommand`.
pub fn base64_utf16le(input: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::with_capacity(input.len() * 2);
    for unit in input.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(target_os = "windows")]
mod win {
    use super::*;
    use crate::surge::mihomo::http::quiet_command;
    use std::fs;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    pub fn is_elevated() -> bool {
        quiet_command("net")
            .arg("session")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    fn current_windows_user() -> String {
        quiet_command("whoami")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| std::env::var("USERNAME").unwrap_or_else(|_| "User".into()))
    }

    pub fn is_tun_autostart_enabled() -> bool {
        quiet_command("schtasks")
            .args(["/Query", "/TN", TUN_AUTOSTART_TASK_NAME, "/FO", "CSV", "/NH"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map(|o| o.status.success() && !o.stdout.is_empty())
            .unwrap_or(false)
    }

    pub(super) fn run_ps_encoded_direct(script: &str, timeout: Duration) -> Result<(), String> {
        let b64 = base64_utf16le(script);
        let mut child = quiet_command("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &b64])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("启动 PowerShell 失败: {e}"))?;
        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(s)) if s.success() => return Ok(()),
                Ok(Some(s)) => {
                    return Err(format!("PowerShell 执行失败（退出码 {s}）"));
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("PowerShell 执行超时".into());
                }
                Err(e) => return Err(format!("等待 PowerShell 失败: {e}")),
            }
        }
    }

    pub(super) fn run_ps_encoded_elevated(script: &str, timeout: Duration) -> Result<(), String> {
        let b64 = base64_utf16le(script);
        let outer = format!(
            "Start-Process -FilePath 'powershell.exe' -ArgumentList @('-NoProfile','-WindowStyle','Hidden','-EncodedCommand','{b64}') -Verb RunAs -WindowStyle Hidden -Wait"
        );
        let outer_b64 = base64_utf16le(&outer);
        let mut child = quiet_command("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &outer_b64])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("启动提权 PowerShell 失败: {e}"))?;
        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(s)) if s.success() => return Ok(()),
                Ok(Some(s)) => {
                    return Err(format!(
                        "提权请求未成功完成（{s}）。若弹出了 UAC 用户账户控制窗口，请点击「是」允许。"
                    ));
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("等待管理员提权确认超时（请在 UAC 弹窗中点击「是」）".into());
                }
                Err(e) => return Err(format!("等待提权进程失败: {e}")),
            }
        }
    }

    pub fn set_tun_autostart(
        enable: bool,
        core: &Path,
        config_dir: &Path,
        config_file: &Path,
    ) -> Result<String, String> {
        if enable {
            if !core.is_file() {
                return Err(format!("mihomo 内核不存在: {}", core.display()));
            }
            if !config_file.is_file() {
                return Err(format!("配置文件不存在: {}", config_file.display()));
            }
        }
        fs::create_dir_all(config_dir).map_err(|e| format!("创建配置目录失败: {e}"))?;
        let work_dir = config_dir;
        let log_file = config_dir.join("mihomo-core.log");
        let cmd_path = config_dir.join("run-mihomo-tun.cmd");
        let vbs_path = config_dir.join("run-mihomo-tun-hidden.vbs");
        let result_file = config_dir.join(".autostart-task-result.txt");

        if enable {
            let cmd_text = render_tun_runner_cmd(core, work_dir, config_file, &log_file);
            let vbs_text = render_tun_runner_vbs(&cmd_path, work_dir);
            fs::write(&cmd_path, cmd_text).map_err(|e| format!("写入启动脚本失败: {e}"))?;
            fs::write(&vbs_path, vbs_text).map_err(|e| format!("写入隐藏启动脚本失败: {e}"))?;
        }

        let _ = fs::remove_file(&result_file);
        let user = current_windows_user();
        let ps = render_task_action_ps(enable, &user, &vbs_path, work_dir, &result_file);

        let run_attempt = |elevated: bool| -> Result<(), String> {
            if elevated {
                run_ps_encoded_elevated(&ps, Duration::from_secs(120))
            } else {
                run_ps_encoded_direct(&ps, Duration::from_secs(60))
            }
        };

        if is_elevated() {
            run_attempt(false)?;
        } else {
            run_attempt(true)?;
        }

        let raw = match fs::read_to_string(&result_file) {
            Ok(raw) => raw,
            Err(e) => {
                if is_tun_autostart_enabled() != enable {
                    return Err(format!("未能读取自启任务执行结果（可能取消了 UAC 提权）: {e}"));
                }
                String::from("OK")
            }
        };
        let text = raw.trim_start_matches('\u{feff}').trim().to_string();
        let _ = fs::remove_file(&result_file);

        if text != "OK" {
            return Err(format!(
                "开机自启设置失败：{}（任务计划变更需要管理员权限，请在弹出的 UAC 窗口点「是」）",
                text.strip_prefix("ERR: ").unwrap_or(&text)
            ));
        }
        if is_tun_autostart_enabled() != enable {
            return Err(if enable {
                "计划任务已执行但系统中未查到自启任务，未开启成功".to_string()
            } else {
                "计划任务已执行但自启任务仍然存在（权限不足），未关闭成功".to_string()
            });
        }
        if text == "OK" {
            if enable {
                Ok(format!(
                    "已开启开机自启任务 {TUN_AUTOSTART_TASK_NAME}（登录后自动以管理员权限启动 mihomo，无需每次确认 UAC）"
                ))
            } else {
                Ok(format!("已关闭开机自启（已移除计划任务 {TUN_AUTOSTART_TASK_NAME}）"))
            }
        } else {
            Err(text.strip_prefix("ERR: ").unwrap_or(&text).to_string())
        }
    }
}

#[cfg(target_os = "windows")]
pub use win::{is_elevated, is_tun_autostart_enabled, set_tun_autostart};

#[cfg(target_os = "windows")]
pub fn run_one_shot_task_ps(script: &str, prefer_elevated: bool) -> Result<(), String> {
    if prefer_elevated && !win::is_elevated() {
        win::run_ps_encoded_elevated(script, Duration::from_secs(120))
    } else {
        win::run_ps_encoded_direct(script, Duration::from_secs(60))
    }
}

#[cfg(target_os = "windows")]
pub fn run_outer_ps(script: &str, timeout: Duration) -> Result<(), String> {
    win::run_ps_encoded_direct(script, timeout)
}

#[cfg(not(target_os = "windows"))]
pub fn run_one_shot_task_ps(_script: &str, _prefer_elevated: bool) -> Result<(), String> {
    Err("当前操作仅支持 Windows 系统".into())
}

#[cfg(not(target_os = "windows"))]
pub fn run_outer_ps(_script: &str, _timeout: Duration) -> Result<(), String> {
    Err("当前操作仅支持 Windows 系统".into())
}

#[cfg(not(target_os = "windows"))]
pub fn is_tun_autostart_enabled() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn set_tun_autostart(
    _enable: bool,
    _core: &Path,
    _config_dir: &Path,
    _config_file: &Path,
) -> Result<String, String> {
    Err("开机自启计划任务目前仅支持 Windows 系统".into())
}

#[cfg(not(target_os = "windows"))]
pub fn is_elevated() -> bool {
    false
}

/// Forces `tun.enable: <value>` in a mihomo YAML text without a full YAML dependency.
pub fn set_tun_enabled_in_yaml(text: &str, enabled: bool) -> String {
    let mut out = Vec::new();
    let mut in_tun = false;
    let mut found_tun = false;
    let mut replaced_enable = false;
    for line in text.lines() {
        if !line.trim_start().is_empty() && !line.trim_start().starts_with('#') {
            if line.starts_with("tun:") {
                in_tun = true;
                found_tun = true;
                replaced_enable = false;
                out.push(line.to_string());
                continue;
            }
            if in_tun && !line.starts_with(' ') && !line.starts_with('\t') {
                if !replaced_enable {
                    out.push(format!("  enable: {enabled}"));
                }
                in_tun = false;
            }
        }
        if in_tun && line.trim_start().starts_with("enable:") {
            out.push(format!("  enable: {enabled}"));
            replaced_enable = true;
            continue;
        }
        out.push(line.to_string());
    }
    if in_tun && !replaced_enable {
        out.push(format!("  enable: {enabled}"));
    }
    if !found_tun {
        out.push("tun:".to_string());
        out.push(format!("  enable: {enabled}"));
        out.push("  stack: mixed".to_string());
        out.push("  auto-route: true".to_string());
        out.push("  auto-detect-interface: true".to_string());
        out.push("  dns-hijack:".to_string());
        out.push("    - any:53".to_string());
    }
    format!("{}\n", out.join("\n").trim_end_matches('\n'))
}

/// Returns true if `tun.enable` is set to true in YAML.
pub fn yaml_tun_enabled(text: &str) -> bool {
    let mut in_tun = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line.starts_with("tun:") {
            in_tun = true;
            continue;
        }
        if in_tun {
            if !line.starts_with(' ') && !line.starts_with('\t') {
                in_tun = false;
            } else if let Some(v) = trimmed.strip_prefix("enable:") {
                return v
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches(['\'', '"'])
                    .eq_ignore_ascii_case("true");
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn yaml_tun_enabled_parses_block() {
        assert!(yaml_tun_enabled("tun:\n  enable: true\n  stack: mixed\n"));
        assert!(!yaml_tun_enabled("tun:\n  enable: false\n"));
        assert!(!yaml_tun_enabled("dns:\n  enable: true\n"));
    }

    #[test]
    fn runner_scripts_and_ps_use_dynamic_paths() {
        let core = PathBuf::from(r"C:\Tools\Surge Pilot\mihomo.exe");
        let dir = PathBuf::from(r"C:\Users\alice\AppData\Roaming\Surge Pilot\mihomo");
        let cfg = dir.join("config.yaml");
        let log = dir.join("mihomo-core.log");
        let cmd = render_tun_runner_cmd(&core, &dir, &cfg, &log);
        assert!(cmd.contains(r#""C:\Tools\Surge Pilot\mihomo.exe" -d "#));
        assert!(!cmd.contains("b1anker"));
        let vbs = render_tun_runner_vbs(&dir.join("run-mihomo-tun.cmd"), &dir);
        assert!(vbs.contains("Chr(34)"));
        assert!(vbs.contains("run-mihomo-tun.cmd"));
        let ps = render_task_action_ps(true, "PC\\alice", &dir.join("run-mihomo-tun-hidden.vbs"), &dir, &dir.join("r.txt"));
        assert!(ps.contains("RunLevel Highest"));
        assert!(ps.contains("PC\\alice"));
        assert!(ps.contains(&TUN_AUTOSTART_TASK_NAME));
    }

    #[test]
    fn task_ps_scripts_verify_result_and_exit_codes() {
        let vbs = std::path::Path::new("C:\\cfg\\run.vbs");
        let wd = std::path::Path::new("C:\\cfg");
        let rf = std::path::Path::new("C:\\cfg\\res.txt");
        let on = render_task_action_ps(true, "u", vbs, wd, rf);
        assert!(on.contains("Register-ScheduledTask"));
        assert!(on.contains("exit 0") && on.contains("exit 1"));
        let off = render_task_action_ps(false, "u", vbs, wd, rf);
        assert!(off.contains("Unregister-ScheduledTask -TaskName"));
        assert!(off.contains("-ErrorAction Stop"));
        assert!(off.contains("Confirm:$false -ErrorAction Stop"));
        assert!(off.contains("Scheduled task still exists"));
        assert!(off.contains("exit 0") && off.contains("exit 1"));
    }

    #[test]
    fn base64_utf16le_known_vector() {
        assert_eq!(base64_utf16le(""), "");
        assert_eq!(base64_utf16le("A"), "QQA=");
        assert_eq!(base64_utf16le("AB"), "QQBCAA==");
    }

    #[test]
    fn set_tun_enabled_updates_or_appends_block() {
        let s = set_tun_enabled_in_yaml("mixed-port: 6152\ntun:\n  enable: false\n  stack: gvisor\ndns:\n  enable: true\n", true);
        assert!(s.contains("tun:\n  enable: true\n  stack: gvisor"));
        assert!(s.contains("dns:\n  enable: true"));
        let appended = set_tun_enabled_in_yaml("mixed-port: 6152\n", true);
        assert!(appended.contains("tun:\n  enable: true\n"));
    }
}
