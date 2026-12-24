use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledApp {
    /// Name shown in Finder / Start Menu (CFBundleDisplayName, CFBundleName, or file stem).
    pub name: String,
    /// Executable file name (e.g. `Cursor` on macOS, `Cursor.exe` on Windows).
    pub executable: String,
    /// Full bundle or executable path.
    pub bundle_path: String,
    pub bundle_id: String,
    /// Best embedded PNG icon bytes extracted from the bundle's `.icns`, if available.
    pub icon_png: Option<Vec<u8>>,
}

#[cfg(any(target_os = "macos", test))]
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[cfg(any(target_os = "macos", test))]
fn text(value: Option<&serde_json::Value>) -> String {
    value
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

/// Extract a crisp Retina-friendly PNG icon directly from a macOS `.icns` byte buffer.
#[cfg(any(target_os = "macos", test))]
pub fn extract_png_from_icns(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 8 || &data[0..4] != b"icns" {
        return None;
    }
    let mut pos = 8usize;
    let mut best: Option<(i32, &[u8])> = None;

    while pos + 8 <= data.len() {
        let tag = &data[pos..pos + 4];
        let len = u32::from_be_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
            as usize;
        if len < 8 || pos + len > data.len() {
            break;
        }
        let payload = &data[pos + 8..pos + len];
        if payload.len() >= 8 && &payload[0..8] == PNG_MAGIC {
            // Prefer 128px / 64px@2x / 256px for sharp Retina 2x icons without huge memory footprint.
            let priority = match tag {
                b"ic12" => 6, // 64@2x (128px)
                b"ic07" => 5, // 128px
                b"ic11" => 4, // 32@2x (64px)
                b"ic13" => 3, // 128@2x (256px)
                b"ic08" => 2, // 256px
                b"ic14" => 1, // 256@2x (512px)
                _ => 0,
            };
            if best.is_none_or(|(best_p, _)| priority > best_p) {
                best = Some((priority, payload));
            }
        }
        pos += len;
    }

    best.map(|(_, bytes)| bytes.to_vec())
}

#[cfg(any(target_os = "macos", test))]
fn load_bundle_icon_png(bundle: &Path, info: &serde_json::Value) -> Option<Vec<u8>> {
    let resources = bundle.join("Contents/Resources");
    if !resources.is_dir() {
        return None;
    }

    let mut candidates = Vec::new();
    for key in ["CFBundleIconFile", "CFBundleIconName"] {
        let name = text(info.get(key));
        if !name.is_empty() {
            let file_name = if name.to_ascii_lowercase().ends_with(".icns") {
                name
            } else {
                format!("{name}.icns")
            };
            candidates.push(resources.join(file_name));
        }
    }

    if let Ok(entries) = fs::read_dir(&resources) {
        let mut extra: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(OsStr::to_str)
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("icns"))
            })
            .collect();
        extra.sort();
        candidates.extend(extra);
    }

    for path in candidates {
        if let Ok(bytes) = fs::read(&path) {
            if let Some(png) = extract_png_from_icns(&bytes) {
                return Some(png);
            }
        }
    }
    None
}

/// Normalize an app/process identifier (bundle path, wildcard, or Helper process name)
/// into candidate lookup keys for icon matching.
pub fn app_icon_lookup_keys(raw: &str) -> Vec<String> {
    let trimmed = raw.trim().trim_matches('"').trim_end_matches('*').trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut keys = Vec::new();
    let lower = trimmed.to_lowercase();
    keys.push(lower.clone());

    // Extract `.app` stem if this looks like a macOS bundle path (e.g. /Applications/Cursor.app/ or /.../Foo.app/*)
    if let Some(app_idx) = lower.rfind(".app") {
        let before = &lower[..app_idx];
        let stem = before.rsplit('/').next().unwrap_or(before).trim();
        if !stem.is_empty() {
            keys.push(stem.to_string());
        }
        let clean_bundle = format!("{}/", &lower[..app_idx + 4]);
        keys.push(clean_bundle);
    }

    // Extract filename and stem for Windows paths or `.exe` process names (e.g. C:\...\Cursor.exe)
    if lower.contains('\\') || lower.ends_with(".exe") {
        let base = lower
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(&lower)
            .trim()
            .to_string();
        if !base.is_empty() {
            keys.push(base.clone());
            if let Some(stem) = base.strip_suffix(".exe") {
                if !stem.is_empty() {
                    keys.push(stem.to_string());
                }
            }
        }
    }

    // Strip common helper / sub-process suffixes iteratively (e.g. "WeChatAppEx Helper" -> "wechat")
    let mut cur = lower.clone();
    if let Some((head, _)) = cur.split_once(" (") {
        cur = head.trim().to_string();
        if !cur.is_empty() {
            keys.push(cur.clone());
        }
    }
    loop {
        let mut stripped_any = false;
        for suffix in [
            " browser helper",
            " helper",
            " renderer",
            " gpu",
            "appex",
            " networking",
            ".exe",
        ] {
            if let Some(stripped) = cur.strip_suffix(suffix) {
                let s = stripped.trim().to_string();
                if !s.is_empty() && s != cur {
                    keys.push(s.clone());
                    cur = s;
                    stripped_any = true;
                    break;
                }
            }
        }
        if !stripped_any {
            break;
        }
    }

    keys
}

#[cfg(any(target_os = "macos", test))]
fn from_info(info: &serde_json::Value, bundle: &Path) -> Option<InstalledApp> {
    let stem = bundle.file_stem()?.to_str()?.trim().to_string();
    let name = [
        text(info.get("CFBundleDisplayName")),
        text(info.get("CFBundleName")),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or_else(|| stem.clone());
    let executable = {
        let value = text(info.get("CFBundleExecutable"));
        if value.is_empty() { stem } else { value }
    };
    let bundle_path = format!("{}/", bundle.to_string_lossy().trim_end_matches('/'));
    let icon_png = load_bundle_icon_png(bundle, info);
    Some(InstalledApp {
        name,
        executable,
        bundle_path,
        bundle_id: text(info.get("CFBundleIdentifier")),
        icon_png,
    })
}

#[cfg(target_os = "macos")]
fn read_info(bundle: &Path) -> Option<serde_json::Value> {
    let plist = bundle.join("Contents/Info.plist");
    let output = Command::new("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-"])
        .arg(&plist)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

#[cfg(target_os = "macos")]
fn scan_dir(dir: &Path, depth: u8, found: &mut Vec<(PathBuf, InstalledApp)>) {
    if depth > 2 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let hidden = path
            .file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|name| name.starts_with('.'));
        if hidden {
            continue;
        }
        if path.extension().and_then(OsStr::to_str) == Some("app") {
            if let Some(info) = read_info(&path)
                && let Some(app) = from_info(&info, &path)
            {
                found.push((path, app));
            }
        } else if path.is_dir() {
            scan_dir(&path, depth + 1, found);
        }
    }
}

#[cfg(any(target_os = "windows", test))]
fn is_ignored_windows_exe(lower_file_name: &str) -> bool {
    matches!(
        lower_file_name,
        "unins000.exe"
            | "unins001.exe"
            | "uninstall.exe"
            | "update.exe"
            | "updater.exe"
            | "squirrel.exe"
            | "crashpad_handler.exe"
            | "elevate.exe"
            | "notification_helper.exe"
            | "chrome_pwa_launcher.exe"
            | "createdump.exe"
    ) || lower_file_name.starts_with("unins")
        || lower_file_name.contains("helper")
        || lower_file_name.contains("crash")
}

#[cfg(any(target_os = "windows", test))]
fn scan_windows_exe_dir(dir: &Path, depth: u8, found: &mut Vec<InstalledApp>) {
    if depth > 2 || found.len() >= 400 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let Some(ext) = path.extension().and_then(OsStr::to_str) else {
                continue;
            };
            if !ext.eq_ignore_ascii_case("exe") {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            let lower = file_name.to_ascii_lowercase();
            if is_ignored_windows_exe(&lower) {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(OsStr::to_str)
                .unwrap_or(file_name)
                .trim()
                .to_string();
            found.push(InstalledApp {
                name: stem,
                executable: file_name.to_string(),
                bundle_path: path.to_string_lossy().into_owned(),
                bundle_id: String::new(),
                icon_png: None,
            });
        } else if path.is_dir() && depth < 2 {
            let skip = path
                .file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|n| {
                    let l = n.to_ascii_lowercase();
                    l.starts_with('.')
                        || matches!(
                            l.as_str(),
                            "windows"
                                | "windowsapps"
                                | "common files"
                                | "temp"
                                | "cache"
                                | "locales"
                                | "resources"
                        )
                });
            if !skip {
                scan_windows_exe_dir(&path, depth + 1, found);
            }
        }
    }
}

#[cfg(any(target_os = "windows", test))]
fn parse_tasklist_csv(stdout: &str) -> Vec<InstalledApp> {
    let mut apps = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let first = trimmed
            .split("\",\"")
            .next()
            .unwrap_or(trimmed)
            .trim_matches('"')
            .trim();
        if !first.to_ascii_lowercase().ends_with(".exe") {
            continue;
        }
        let lower = first.to_ascii_lowercase();
        if is_ignored_windows_exe(&lower)
            || matches!(
                lower.as_str(),
                "svchost.exe"
                    | "system"
                    | "csrss.exe"
                    | "lsass.exe"
                    | "services.exe"
                    | "smss.exe"
                    | "wininit.exe"
                    | "winlogon.exe"
                    | "dwm.exe"
                    | "conhost.exe"
                    | "tasklist.exe"
                    | "runtimebroker.exe"
                    | "fontdrvhost.exe"
                    | "spoolsv.exe"
                    | "registry"
            )
        {
            continue;
        }
        let stem = first
            .strip_suffix(".exe")
            .or_else(|| first.strip_suffix(".EXE"))
            .unwrap_or(first)
            .to_string();
        apps.push(InstalledApp {
            name: stem,
            executable: first.to_string(),
            bundle_path: first.to_string(),
            bundle_id: "running-process".to_string(),
            icon_png: None,
        });
    }
    apps
}

#[cfg(target_os = "macos")]
pub fn discover_installed_apps() -> Vec<InstalledApp> {
    let mut roots = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(home).join("Applications"));
    }
    let mut found = Vec::new();
    for root in roots {
        scan_dir(&root, 0, &mut found);
    }
    let mut seen = BTreeSet::new();
    let mut apps: Vec<InstalledApp> = found
        .into_iter()
        .filter_map(|(path, app)| {
            let key = fs::canonicalize(&path).unwrap_or(path);
            seen.insert(key).then_some(app)
        })
        .collect();
    apps.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.bundle_path.cmp(&b.bundle_path))
    });
    apps
}

#[cfg(target_os = "windows")]
pub fn discover_installed_apps() -> Vec<InstalledApp> {
    let mut found = Vec::new();
    let mut roots = Vec::new();
    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(v) = std::env::var_os(env_key) {
            roots.push(PathBuf::from(v));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local_path = PathBuf::from(local);
        roots.push(local_path.join("Programs"));
        roots.push(local_path.join("Microsoft\\WindowsApps"));
    }
    for root in roots {
        scan_windows_exe_dir(&root, 0, &mut found);
    }
    // Also include currently running user processes so portable/custom-path tools (e.g. SunBrowser.exe, claude.exe) appear.
    if let Ok(out) = Command::new("tasklist").args(["/FO", "CSV", "/NH"]).output() {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            found.extend(parse_tasklist_csv(&stdout));
        }
    }

    let mut seen = BTreeSet::new();
    let mut apps: Vec<InstalledApp> = found
        .into_iter()
        .filter(|app| seen.insert(app.executable.to_ascii_lowercase()))
        .collect();
    apps.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.executable.to_lowercase().cmp(&b.executable.to_lowercase()))
    });
    apps
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn discover_installed_apps() -> Vec<InstalledApp> {
    let mut seen = BTreeSet::new();
    let mut apps = Vec::new();
    let mut dirs = vec![PathBuf::from("/usr/share/applications")];
    if let Some(home) = crate::platform::home_dir() {
        dirs.push(home.join(".local/share/applications"));
    }
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(OsStr::to_str) != Some("desktop") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let mut name = String::new();
            let mut exec = String::new();
            for line in text.lines() {
                if name.is_empty() {
                    if let Some(v) = line.strip_prefix("Name=") {
                        name = v.trim().to_string();
                    }
                }
                if exec.is_empty() {
                    if let Some(v) = line.strip_prefix("Exec=") {
                        let bin = v.trim().split_whitespace().next().unwrap_or("");
                        exec = Path::new(bin)
                            .file_name()
                            .and_then(OsStr::to_str)
                            .unwrap_or(bin)
                            .to_string();
                    }
                }
            }
            if !exec.is_empty() && seen.insert(exec.to_ascii_lowercase()) {
                apps.push(InstalledApp {
                    name: if name.is_empty() { exec.clone() } else { name },
                    executable: exec.clone(),
                    bundle_path: exec,
                    bundle_id: String::new(),
                    icon_png: None,
                });
            }
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_display_name_and_keeps_executable() {
        let info = serde_json::json!({
            "CFBundleDisplayName": "企业微信",
            "CFBundleName": "WeCom",
            "CFBundleExecutable": "企业微信",
            "CFBundleIdentifier": "com.tencent.WeWorkMac"
        });
        let app = from_info(&info, Path::new("/Applications/企业微信.app")).unwrap();
        assert_eq!(app.name, "企业微信");
        assert_eq!(app.executable, "企业微信");
        assert_eq!(app.bundle_path, "/Applications/企业微信.app/");
        assert_eq!(app.bundle_id, "com.tencent.WeWorkMac");
    }

    #[test]
    fn falls_back_to_bundle_name_and_stem() {
        let info = serde_json::json!({"CFBundleName": "Chrome"});
        let app = from_info(&info, Path::new("/Applications/Google Chrome.app")).unwrap();
        assert_eq!(app.name, "Chrome");
        assert_eq!(app.executable, "Google Chrome");
        assert_eq!(app.bundle_path, "/Applications/Google Chrome.app/");
    }

    #[test]
    fn extracts_best_png_chunk_from_icns() {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"icns");
        buf.extend_from_slice(&0u32.to_be_bytes());
        // Low-priority 256px chunk (ic08)
        let p1 = [PNG_MAGIC.as_slice(), b"low"].concat();
        buf.extend_from_slice(b"ic08");
        buf.extend_from_slice(&((p1.len() + 8) as u32).to_be_bytes());
        buf.extend_from_slice(&p1);
        // High-priority 64@2x chunk (ic12)
        let p2 = [PNG_MAGIC.as_slice(), b"best"].concat();
        buf.extend_from_slice(b"ic12");
        buf.extend_from_slice(&((p2.len() + 8) as u32).to_be_bytes());
        buf.extend_from_slice(&p2);
        let total = buf.len() as u32;
        buf[4..8].copy_from_slice(&total.to_be_bytes());

        assert_eq!(extract_png_from_icns(&buf).unwrap(), p2);
    }

    #[test]
    fn normalizes_helper_and_bundle_icon_keys() {
        let keys = app_icon_lookup_keys("Google Chrome Helper (Aperitif)");
        assert!(keys.iter().any(|k| k == "google chrome"));
        let keys2 = app_icon_lookup_keys("WeChatAppEx Helper");
        assert!(keys2.iter().any(|k| k == "wechat"));
        let keys3 = app_icon_lookup_keys("/Applications/Cursor.app/");
        assert!(keys3.iter().any(|k| k == "cursor"));
        let keys4 = app_icon_lookup_keys(r"C:\Program Files\Cursor\Cursor.exe");
        assert!(keys4.iter().any(|k| k == "cursor.exe"));
        assert!(keys4.iter().any(|k| k == "cursor"));
    }

    #[test]
    fn scans_windows_exe_directory_and_filters_helpers() {
        let dir = tempfile::tempdir().unwrap();
        let app_dir = dir.path().join("Cursor");
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(app_dir.join("Cursor.exe"), b"").unwrap();
        fs::write(app_dir.join("unins000.exe"), b"").unwrap();
        fs::write(app_dir.join("crashpad_handler.exe"), b"").unwrap();

        let mut found = Vec::new();
        scan_windows_exe_dir(dir.path(), 0, &mut found);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Cursor");
        assert_eq!(found[0].executable, "Cursor.exe");
    }

    #[test]
    fn parses_windows_tasklist_csv_and_skips_system_processes() {
        let csv = "\"svchost.exe\",\"1234\",\"Services\",\"0\",\"12,000 K\"\n\"SunBrowser.exe\",\"5678\",\"Console\",\"1\",\"180,000 K\"\n\"claude.exe\",\"9012\",\"Console\",\"1\",\"45,000 K\"\n";
        let apps = parse_tasklist_csv(csv);
        let names: Vec<&str> = apps.iter().map(|a| a.executable.as_str()).collect();
        assert_eq!(names, vec!["SunBrowser.exe", "claude.exe"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn scans_app_bundles_in_directory() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("Demo Tool.app");
        fs::create_dir_all(bundle.join("Contents")).unwrap();
        fs::write(
            bundle.join("Contents/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleDisplayName</key><string>演示工具</string>
<key>CFBundleExecutable</key><string>DemoTool</string>
<key>CFBundleIdentifier</key><string>com.example.demo</string>
</dict></plist>"#,
        )
        .unwrap();
        let mut found = Vec::new();
        scan_dir(dir.path(), 0, &mut found);
        assert_eq!(found.len(), 1);
        let app = &found[0].1;
        assert_eq!(app.name, "演示工具");
        assert_eq!(app.executable, "DemoTool");
        assert!(app.bundle_path.ends_with("Demo Tool.app/"));
    }
}
