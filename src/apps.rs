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
    /// Best embedded PNG icon bytes extracted from the bundle's `.icns`, if available.
    pub icon_png: Option<Vec<u8>>,
}

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

fn text(value: Option<&serde_json::Value>) -> String {
    value
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

/// Extract a crisp Retina-friendly PNG icon directly from a macOS `.icns` byte buffer.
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

    // Extract `.app` stem if this looks like a bundle path (e.g. /Applications/Cursor.app/ or /.../Foo.app/*)
    if let Some(app_idx) = lower.rfind(".app") {
        let before = &lower[..app_idx];
        let stem = before.rsplit('/').next().unwrap_or(before).trim();
        if !stem.is_empty() {
            keys.push(stem.to_string());
        }
        let clean_bundle = format!("{}/", &lower[..app_idx + 4]);
        keys.push(clean_bundle);
    }

    // Strip common macOS helper / sub-process suffixes iteratively (e.g. "WeChatAppEx Helper" -> "wechat")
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
