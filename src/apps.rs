use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledApp {
    /// Name shown in Finder / Launchpad (CFBundleDisplayName, CFBundleName, or file name).
    pub name: String,
    /// Executable file name (CFBundleExecutable), used by PROCESS-NAME filename mode.
    pub executable: String,
    /// Bundle path with a trailing slash, used by PROCESS-NAME App Bundle Mode.
    pub bundle_path: String,
    pub bundle_id: String,
}

fn text(value: Option<&serde_json::Value>) -> String {
    value
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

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
    Some(InstalledApp {
        name,
        executable,
        bundle_path,
        bundle_id: text(info.get("CFBundleIdentifier")),
    })
}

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
