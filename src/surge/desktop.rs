//! Cross-platform self-update from GitHub Releases (macOS `.dmg` and Windows
//! `.zip`), plus pure-Rust helpers shared with tests.
//!
//! Proxy cores (Surge / mihomo) run independently from the GUI process;
//! restarting Surge Pilot for an update never interrupts proxy traffic.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::platform;
#[cfg(target_os = "windows")]
use crate::platform::base64_utf16le;
use crate::platform::quiet_command;

const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/B1anker/surge-pilot/releases/latest";
const MAX_EXE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub tag: String,
    pub version: String,
    pub html_url: String,
    pub published_at: String,
    pub body: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub sha256: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DownloadStage {
    #[default]
    Downloading,
    Verifying,
    Extracting,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub stage: DownloadStage,
}

impl DownloadProgress {
    pub fn fraction(&self) -> f32 {
        match self.stage {
            DownloadStage::Verifying | DownloadStage::Extracting => 1.0,
            DownloadStage::Downloading => {
                if self.total_bytes == 0 {
                    0.0
                } else {
                    (self.downloaded_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateState {
    #[serde(default)]
    pub last_check_unix: u64,
    #[serde(default)]
    pub pending_version: String,
    #[serde(default)]
    pub previous_version: String,
}

/// Parses `vX.Y.Z` or `X.Y.Z-pre` into numeric core + optional prerelease string.
fn parse_semver(tag: &str) -> Option<((u64, u64, u64), Option<String>)> {
    let trimmed = tag.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = match trimmed.split_once('-') {
        Some((c, p)) => (c, Some(p.to_string())),
        None => (trimmed, None),
    };
    let nums: Vec<&str> = core.split('.').collect();
    if nums.is_empty() || nums.len() > 3 {
        return None;
    }
    let mut parsed = [0u64; 3];
    for (i, part) in nums.iter().enumerate() {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        parsed[i] = part.parse().ok()?;
    }
    Some(((parsed[0], parsed[1], parsed[2]), pre))
}

fn compare_prerelease(a: &str, b: &str) -> std::cmp::Ordering {
    let left: Vec<&str> = a.split('.').collect();
    let right: Vec<&str> = b.split('.').collect();
    for i in 0..left.len().max(right.len()) {
        match (left.get(i), right.get(i)) {
            (None, None) => return std::cmp::Ordering::Equal,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(l), Some(r)) => {
                if l == r {
                    continue;
                }
                let ln = l.parse::<u64>().ok().filter(|_| l.chars().all(|c| c.is_ascii_digit()));
                let rn = r.parse::<u64>().ok().filter(|_| r.chars().all(|c| c.is_ascii_digit()));
                let ord = match (ln, rn) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => l.cmp(r),
                };
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
        }
    }
    std::cmp::Ordering::Equal
}

/// True when `latest_tag` is a strictly newer version than `current_version`.
pub fn version_is_newer(latest_tag: &str, current_version: &str) -> bool {
    let Some((lc, lp)) = parse_semver(latest_tag) else {
        return false;
    };
    let Some((cc, cp)) = parse_semver(current_version) else {
        return true;
    };
    if lc != cc {
        return lc > cc;
    }
    match (lp, cp) {
        (None, None) => false,
        (Some(_), None) => false, // prerelease of same version is older than release
        (None, Some(_)) => true,
        (Some(l), Some(p)) => compare_prerelease(&l, &p) == std::cmp::Ordering::Greater,
    }
}

fn extract_sha256_digest(value: Option<&serde_json::Value>) -> Option<String> {
    let raw = value?.as_str()?.trim();
    let hex = raw.strip_prefix("sha256:").unwrap_or(raw).trim();
    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

fn parse_release_json_with(
    body: &[u8],
    exact_name: impl Fn(&str) -> String,
    fuzzy_match: impl Fn(&str) -> bool,
    missing_err: impl Fn(&str) -> String,
) -> Result<UpdateInfo, String> {
    let val: serde_json::Value =
        serde_json::from_slice(body).map_err(|e| format!("解析 GitHub Release JSON 失败: {e}"))?;
    if let Some(msg) = val.get("message").and_then(|m| m.as_str()) {
        return Err(format!("GitHub API 返回错误：{msg}"));
    }
    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if tag.is_empty() {
        return Err("Release 信息缺少 tag_name".to_string());
    }
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let html_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let published_at = val
        .get("published_at")
        .and_then(|v| v.as_str())
        .map(|s| s.split('T').next().unwrap_or(s).trim().to_string())
        .unwrap_or_default();
    let body = val
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let empty = Vec::new();
    let assets = val
        .get("assets")
        .and_then(|a| a.as_array())
        .unwrap_or(&empty);

    let exact = exact_name(&version).to_ascii_lowercase();
    let mut picked: Option<&serde_json::Value> = None;
    for want_exact in [true, false] {
        for a in assets {
            let name = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let lower = name.to_ascii_lowercase();
            let matches = if want_exact {
                lower == exact
            } else {
                fuzzy_match(&lower)
            };
            if matches {
                picked = Some(a);
                break;
            }
        }
        if picked.is_some() {
            break;
        }
    }
    let Some(asset) = picked else {
        return Err(missing_err(&tag));
    };
    let asset_url = asset
        .get("browser_download_url")
        .and_then(|u| u.as_str())
        .unwrap_or("")
        .to_string();
    let parsed_url = url::Url::parse(&asset_url).map_err(|e| format!("资产下载地址无效: {e}"))?;
    if parsed_url.scheme() != "https" {
        return Err("资产下载地址不是 HTTPS，已拒绝".to_string());
    }
    Ok(UpdateInfo {
        tag,
        version,
        html_url,
        published_at,
        body,
        asset_name: asset
            .get("name")
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string(),
        asset_url,
        asset_size: asset.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
        sha256: extract_sha256_digest(asset.get("digest")),
    })
}

/// Parses a GitHub release JSON body and picks the Windows x86_64 zip asset.
pub fn parse_windows_release_json(body: &[u8]) -> Result<UpdateInfo, String> {
    parse_release_json_with(
        body,
        |version| format!("Surge-Pilot-{version}-windows-x86_64.zip"),
        |lower| {
            lower.ends_with(".zip")
                && lower.contains("windows")
                && (lower.contains("x86_64") || lower.contains("x64"))
        },
        |tag| format!("Release {tag} 暂未找到 Windows x86_64 压缩包资产"),
    )
}

/// Parses a GitHub release JSON body and picks the macOS Apple Silicon DMG asset.
pub fn parse_macos_release_json(body: &[u8]) -> Result<UpdateInfo, String> {
    parse_release_json_with(
        body,
        |version| format!("Surge-Pilot-{version}-macos-arm64.dmg"),
        |lower| {
            lower.ends_with(".dmg")
                && lower.contains("macos")
                && (lower.contains("arm64") || lower.contains("aarch64"))
        },
        |tag| format!("Release {tag} 暂未找到 macOS Apple Silicon DMG 资产"),
    )
}

/// Fetches the latest release from GitHub for the current platform (even if not newer).
pub fn fetch_latest_release() -> Result<UpdateInfo, String> {
    let mut last_err = String::new();
    for attempt in 0..2 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(800));
        }
        let out = quiet_command(platform::curl_bin())
            .args([
                "-sS",
                "-L",
                "--max-redirs",
                "5",
                "--proto",
                "=http,https",
                "--proto-redir",
                "=http,https",
                "--max-time",
                "25",
                "-A",
                "Surge-Pilot",
                "-H",
                "Accept: application/vnd.github+json",
                "-w",
                "\n%{http_code}",
                GITHUB_LATEST_RELEASE_API,
            ])
            .stdin(Stdio::null())
            .output();
        let Ok(out) = out else {
            last_err = "调用 curl 失败（系统缺少 curl？）".to_string();
            continue;
        };
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            last_err = if err.is_empty() {
                format!("网络请求失败（exit {:?}）", out.status.code())
            } else {
                err
            };
            continue;
        }
        let Some(nl) = out.stdout.iter().rposition(|&b| b == b'\n') else {
            last_err = "无法解析 GitHub API 响应".to_string();
            continue;
        };
        let status: u16 = String::from_utf8_lossy(&out.stdout[nl + 1..])
            .trim()
            .parse()
            .unwrap_or(0);
        let body = &out.stdout[..nl];
        if !(200..300).contains(&status) {
            last_err = format!(
                "GitHub API 返回 HTTP {status}（可能是访问频率限制或网络代理未对 API 生效）"
            );
            if matches!(status, 403 | 429 | 500..=599) {
                continue;
            }
            return Err(last_err);
        }
        return if cfg!(target_os = "macos") {
            parse_macos_release_json(body)
        } else {
            parse_windows_release_json(body)
        };
    }
    Err(if last_err.is_empty() {
        "获取最新版本信息失败".to_string()
    } else {
        last_err
    })
}

pub fn check_latest_update() -> Result<Option<UpdateInfo>, String> {
    let latest = fetch_latest_release()?;
    if version_is_newer(&latest.tag, env!("CARGO_PKG_VERSION")) {
        Ok(Some(latest))
    } else {
        Ok(None)
    }
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Pure-Rust SHA-256 (hex lowercase) so updates can verify GitHub's asset digest
/// without spawning extra processes.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut padded = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for block in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for v in h {
        out.push_str(&format!("{v:08x}"));
    }
    out
}

fn entry_matches_name(entry_name: &str, target: &str) -> bool {
    Path::new(entry_name)
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(target))
}

/// Extracts `surge-pilot.exe` (and README if present) from a verified update zip
/// into `out_dir`. Pure Rust, no external unzip process.
pub fn extract_app_zip(zip_path: &Path, out_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("创建更新解压目录失败: {e}"))?;
    let file = fs::File::open(zip_path).map_err(|e| format!("打开更新压缩包失败: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("更新包不是有效的 zip: {e}"))?;
    let mut exe_idx = None;
    let mut readme_idx = None;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("读取 zip 条目失败: {e}"))?;
        if !entry.is_file() {
            continue;
        }
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let name_str = name.to_string_lossy().replace('\\', "/");
        if entry_matches_name(&name_str, "surge-pilot.exe") {
            exe_idx = Some(i);
        } else if entry_matches_name(&name_str, "README-Windows.md") {
            readme_idx = Some(i);
        }
    }
    let Some(idx) = exe_idx else {
        return Err("更新压缩包内未找到 surge-pilot.exe，已取消更新".to_string());
    };
    let entry = archive
        .by_index(idx)
        .map_err(|e| format!("读取 exe 条目失败: {e}"))?;
    let size = entry.size();
    if size < 512 || size > MAX_EXE_BYTES {
        return Err(format!("更新包内 exe 大小异常（{size} 字节），已拒绝"));
    }
    let mut buf = Vec::with_capacity(size as usize);
    entry
        .take(MAX_EXE_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("解压 exe 失败: {e}"))?;
    if !buf.starts_with(b"MZ") {
        return Err("更新包内的文件不是有效的 Windows 可执行文件，已拒绝".to_string());
    }
    let out_exe = out_dir.join("surge-pilot.exe");
    fs::write(&out_exe, &buf).map_err(|e| format!("写入新版本 exe 失败: {e}"))?;

    if let Some(ridx) = readme_idx {
        if let Ok(rentry) = archive.by_index(ridx) {
            let mut rbuf = Vec::new();
            if rentry.take(4 * 1024 * 1024).read_to_end(&mut rbuf).is_ok() {
                fs::write(out_dir.join("README-Windows.md"), rbuf).ok();
            }
        }
    }
    Ok(out_exe)
}

#[cfg(target_os = "macos")]
fn is_valid_macho_header(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
    matches!(
        magic,
        [0xFE, 0xED, 0xFA, 0xCE]
            | [0xCE, 0xFA, 0xED, 0xFE]
            | [0xFE, 0xED, 0xFA, 0xCF]
            | [0xCF, 0xFA, 0xED, 0xFE]
            | [0xCA, 0xFE, 0xBA, 0xBE]
            | [0xBE, 0xBA, 0xFE, 0xCA]
    )
}

/// Mounts a verified macOS DMG, validates the bundled `Surge Pilot.app` binary,
/// and copies the `.app` bundle into `out_dir/Surge Pilot.app` via `ditto`.
#[cfg(target_os = "macos")]
pub fn extract_app_dmg(dmg_path: &Path, out_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("创建更新解压目录失败: {e}"))?;
    let mount_dir = out_dir.join("mnt");
    let _ = fs::remove_dir_all(&mount_dir);
    fs::create_dir_all(&mount_dir).map_err(|e| format!("创建 DMG 挂载目录失败: {e}"))?;

    let attach = quiet_command("hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
        .arg(&mount_dir)
        .arg(dmg_path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("挂载 DMG 失败: {e}"))?;
    if !attach.status.success() {
        let _ = fs::remove_dir_all(&mount_dir);
        let err = String::from_utf8_lossy(&attach.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "挂载更新 DMG 失败".to_string()
        } else {
            format!("挂载更新 DMG 失败：{err}")
        });
    }

    let result = (|| -> Result<PathBuf, String> {
        let preferred = mount_dir.join("Surge Pilot.app");
        let src_app = if preferred.is_dir() {
            preferred
        } else {
            fs::read_dir(&mount_dir)
                .map_err(|e| format!("读取 DMG 内容失败: {e}"))?
                .filter_map(|e| e.ok().map(|x| x.path()))
                .find(|p| p.is_dir() && p.extension().is_some_and(|ext| ext == "app"))
                .ok_or_else(|| "更新 DMG 内未找到 Surge Pilot.app，已取消更新".to_string())?
        };
        let bin = src_app.join("Contents/MacOS/surge-pilot");
        let meta = fs::metadata(&bin)
            .map_err(|_| "更新包内缺少 Contents/MacOS/surge-pilot，已拒绝".to_string())?;
        if meta.len() < 512 || meta.len() > MAX_EXE_BYTES {
            return Err(format!("更新包内主程序大小异常（{} 字节），已拒绝", meta.len()));
        }
        let mut header = [0u8; 4];
        fs::File::open(&bin)
            .and_then(|mut f| f.read_exact(&mut header))
            .map_err(|e| format!("读取更新包主程序失败: {e}"))?;
        if !is_valid_macho_header(&header) {
            return Err("更新包内的文件不是有效的 macOS 可执行文件，已拒绝".to_string());
        }

        let staged_app = out_dir.join("Surge Pilot.app");
        let _ = fs::remove_dir_all(&staged_app);
        let copy = quiet_command("ditto")
            .arg(&src_app)
            .arg(&staged_app)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("复制更新应用失败: {e}"))?;
        if !copy.status.success() {
            let err = String::from_utf8_lossy(&copy.stderr).trim().to_string();
            return Err(if err.is_empty() {
                "复制更新应用包失败".to_string()
            } else {
                format!("复制更新应用包失败：{err}")
            });
        }
        Ok(staged_app)
    })();

    let _ = quiet_command("hdiutil")
        .args(["detach", "-force"])
        .arg(&mount_dir)
        .stdin(Stdio::null())
        .output();
    let _ = fs::remove_dir_all(&mount_dir);
    if result.is_ok() {
        let _ = fs::remove_file(dmg_path);
    }
    result
}

/// Downloads the update archive (`.dmg` on macOS, `.zip` on Windows), verifies
/// size + SHA-256 (when GitHub supplies a digest), and stages the new app into
/// `<staging_root>/stage-<version>/`.
pub fn download_and_stage(info: &UpdateInfo, staging_root: &Path) -> Result<PathBuf, String> {
    let progress = Arc::new(Mutex::new(DownloadProgress::default()));
    download_and_stage_with_progress(info, staging_root, &progress)
}

pub fn download_and_stage_with_progress(
    info: &UpdateInfo,
    staging_root: &Path,
    progress: &Arc<Mutex<DownloadProgress>>,
) -> Result<PathBuf, String> {
    if info.asset_url.is_empty() {
        return Err("更新资产缺少下载地址".to_string());
    }
    if let Ok(mut p) = progress.lock() {
        p.downloaded_bytes = 0;
        p.total_bytes = info.asset_size;
        p.stage = DownloadStage::Downloading;
    }
    fs::create_dir_all(staging_root).map_err(|e| format!("创建更新缓存目录失败: {e}"))?;
    // Clean older staging directories so old installers don't accumulate.
    if let Ok(entries) = fs::read_dir(staging_root) {
        for entry in entries.filter_map(|e| e.ok()) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("stage-") && entry.path().is_dir() {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
    let safe_tag: String = info
        .version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
        .collect();
    let stage_dir = staging_root.join(format!("stage-{safe_tag}"));
    fs::create_dir_all(&stage_dir).map_err(|e| format!("创建本次更新目录失败: {e}"))?;
    let pkg_name = if cfg!(target_os = "macos") {
        "package.dmg"
    } else {
        "package.zip"
    };
    let pkg_path = stage_dir.join(pkg_name);

    let mut child = quiet_command(platform::curl_bin())
        .args([
            "-sS",
            "-L",
            "--fail",
            "--max-redirs",
            "5",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            "300",
            "-A",
            "Surge-Pilot",
            "-o",
        ])
        .arg(&pkg_path)
        .arg(&info.asset_url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("调用 curl 下载更新包失败: {e}"))?;

    let status = loop {
        if let Ok(meta) = fs::metadata(&pkg_path) {
            if let Ok(mut p) = progress.lock() {
                p.downloaded_bytes = meta.len();
            }
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(format!("等待下载进程失败: {e}")),
        }
    };
    let mut stderr_buf = Vec::new();
    if let Some(mut se) = child.stderr.take() {
        let _ = se.read_to_end(&mut stderr_buf);
    }
    if !status.success() {
        let err = String::from_utf8_lossy(&stderr_buf).trim().to_string();
        return Err(if err.is_empty() {
            format!("下载更新包失败（exit {:?}）", status.code())
        } else {
            format!("下载更新包失败：{err}")
        });
    }
    let len = fs::metadata(&pkg_path)
        .map_err(|e| format!("读取下载的更新包失败: {e}"))?
        .len();
    if let Ok(mut p) = progress.lock() {
        p.downloaded_bytes = len;
        if p.total_bytes == 0 {
            p.total_bytes = len;
        }
        p.stage = DownloadStage::Verifying;
    }
    if info.asset_size > 0 && len != info.asset_size {
        return Err(format!(
            "更新包大小不一致（期望 {} 字节，实际 {len} 字节），已丢弃",
            info.asset_size
        ));
    }
    if let Some(expected) = info.sha256.as_deref() {
        let bytes = fs::read(&pkg_path).map_err(|e| format!("读取更新包计算校验和失败: {e}"))?;
        let actual = sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_dir_all(&stage_dir);
            return Err("更新包 SHA-256 校验不一致，已丢弃（不会安装）".to_string());
        }
    }
    if let Ok(mut p) = progress.lock() {
        p.stage = DownloadStage::Extracting;
    }
    #[cfg(target_os = "macos")]
    {
        extract_app_dmg(&pkg_path, &stage_dir)
    }
    #[cfg(not(target_os = "macos"))]
    {
        extract_app_zip(&pkg_path, &stage_dir)
    }
}

pub fn strip_utf8_bom(s: &str) -> &str {
    s.strip_prefix('\u{feff}').unwrap_or(s)
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn update_state_path(support_dir: &Path) -> PathBuf {
    support_dir.join("app-update.json")
}

pub fn read_update_state_from(support_dir: &Path) -> UpdateState {
    fs::read_to_string(update_state_path(support_dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn write_update_state_to(support_dir: &Path, state: &UpdateState) {
    if fs::create_dir_all(support_dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(state) {
        let _ = fs::write(update_state_path(support_dir), json);
    }
}

pub fn read_update_state() -> UpdateState {
    read_update_state_from(&platform::support_dir())
}

pub fn write_update_state(state: &UpdateState) {
    write_update_state_to(&platform::support_dir(), state);
}

pub fn mark_update_check_attempt(now: u64) {
    let mut st = read_update_state();
    st.last_check_unix = now;
    write_update_state(&st);
}

pub fn should_auto_check(now: u64, interval_secs: u64) -> bool {
    let st = read_update_state();
    st.last_check_unix == 0 || now.saturating_sub(st.last_check_unix) >= interval_secs
}

/// Fixed PowerShell updater script. Runs detached after the GUI exits:
/// waits for the old PID, copies the staged exe (and README) over the running
/// location with retries, writes OK/ERR result file, and relaunches the app.
pub fn update_apply_script() -> &'static str {
    "$ErrorActionPreference='Stop'; \
     $res = $env:SP_RESULT_FILE; \
     try { \
       $pidToWait = [int]$env:SP_OLD_PID; \
       $deadline = (Get-Date).AddSeconds(60); \
       while ((Get-Process -Id $pidToWait -ErrorAction SilentlyContinue) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 300 }; \
       Start-Sleep -Milliseconds 500; \
       $copied = $false; \
       for ($i = 0; $i -lt 40; $i++) { \
         try { Copy-Item -LiteralPath $env:SP_NEW_EXE -Destination $env:SP_TARGET_EXE -Force -ErrorAction Stop; $copied = $true; break } \
         catch { Start-Sleep -Milliseconds 500 } \
       }; \
       if (-not $copied) { throw 'New exe could not replace target exe (file still locked)' }; \
       if ($env:SP_README_SRC -and (Test-Path -LiteralPath $env:SP_README_SRC)) { \
         $dstDir = Split-Path -Parent $env:SP_TARGET_EXE; \
         Copy-Item -LiteralPath $env:SP_README_SRC -Destination (Join-Path $dstDir 'README-Windows.md') -Force -ErrorAction SilentlyContinue \
       }; \
       'OK' | Out-File -FilePath $res -Encoding utf8; \
       Start-Process -FilePath $env:SP_TARGET_EXE -WorkingDirectory (Split-Path -Parent $env:SP_TARGET_EXE); \
       exit 0 \
     } catch { \
       ('ERR: ' + $_.Exception.Message) | Out-File -FilePath $res -Encoding utf8; \
       try { if (Test-Path -LiteralPath $env:SP_TARGET_EXE) { Start-Process -FilePath $env:SP_TARGET_EXE -WorkingDirectory (Split-Path -Parent $env:SP_TARGET_EXE) } } catch {}; \
       exit 1 \
     }"
}

/// Resolves the enclosing `.app` bundle path when running from a macOS app bundle
/// (e.g. `/Applications/Surge Pilot.app/Contents/MacOS/surge-pilot` -> `/Applications/Surge Pilot.app`).
pub fn current_macos_app_bundle(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name().and_then(|s| s.to_str()) != Some("MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name().and_then(|s| s.to_str()) != Some("Contents") {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    if app_dir.extension().and_then(|s| s.to_str()) != Some("app") {
        return None;
    }
    Some(app_dir.to_path_buf())
}

/// Fixed POSIX shell updater script for macOS. Runs detached after the GUI exits:
/// waits for the old PID, backs up the existing `.app`, copies the staged `.app`
/// into place with `ditto`, clears quarantine attributes, writes OK/ERR, and relaunches.
pub fn macos_update_apply_script() -> &'static str {
    "set -eu\n\
     old_pid=\"$SP_OLD_PID\"\n\
     new_app=\"$SP_NEW_APP\"\n\
     target_app=\"$SP_TARGET_APP\"\n\
     res=\"$SP_RESULT_FILE\"\n\
     backup=\"${target_app}.sp-old-$$\"\n\
     i=0\n\
     while kill -0 \"$old_pid\" 2>/dev/null && [ \"$i\" -lt 100 ]; do\n\
       sleep 0.3\n\
       i=$((i + 1))\n\
     done\n\
     sleep 0.3\n\
     fail() {\n\
       printf 'ERR: %s\\n' \"$1\" > \"$res\"\n\
       if [ -d \"$backup\" ] && [ ! -d \"$target_app\" ]; then\n\
         mv \"$backup\" \"$target_app\" 2>/dev/null || true\n\
       fi\n\
       if [ -d \"$target_app\" ]; then\n\
         open -n \"$target_app\" 2>/dev/null || true\n\
       fi\n\
       exit 1\n\
     }\n\
     rm -rf \"$backup\" 2>/dev/null || true\n\
     if [ -d \"$target_app\" ]; then\n\
       mv \"$target_app\" \"$backup\" || fail '无法备份旧版本应用（目录权限不足）'\n\
     fi\n\
     if ! ditto \"$new_app\" \"$target_app\"; then\n\
       rm -rf \"$target_app\" 2>/dev/null || true\n\
       fail '无法写入新版本应用'\n\
     fi\n\
     xattr -dr com.apple.quarantine \"$target_app\" 2>/dev/null || true\n\
     rm -rf \"$backup\" 2>/dev/null || true\n\
     printf 'OK\\n' > \"$res\"\n\
     open -n \"$target_app\"\n"
}

/// Prepares the detached updater and records `pending_version` so the relaunched
/// app can report whether the update landed. Caller must quit the GUI afterwards.
pub fn spawn_apply_update(staged_path: &Path, new_version: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        if !staged_path.is_dir() {
            return Err(format!("待更新应用包不存在: {}", staged_path.display()));
        }
        let exe = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {e}"))?;
        let target_app = current_macos_app_bundle(&exe).ok_or_else(|| {
            "当前不是从 Surge Pilot.app 运行，请打开已安装的应用或使用 Homebrew 更新".to_string()
        })?;
        let target_parent = target_app.parent().ok_or("当前应用路径无父目录")?;
        let probe = target_parent.join(format!(".sp-update-probe-{}.tmp", std::process::id()));
        fs::write(&probe, b"ok").map_err(|e| {
            format!(
                "当前应用所在目录（{}）不可写：{e}，请检查权限或用 Homebrew 更新",
                target_parent.display()
            )
        })?;
        let _ = fs::remove_file(&probe);

        let stage_dir = staged_path.parent().ok_or("更新暂存路径无效")?;
        let result_file = stage_dir.join("apply-result.txt");
        let _ = fs::remove_file(&result_file);

        let mut st = read_update_state();
        st.pending_version = new_version.to_string();
        st.previous_version = env!("CARGO_PKG_VERSION").to_string();
        write_update_state(&st);

        std::process::Command::new("/bin/sh")
            .args(["-c", macos_update_apply_script()])
            .env("SP_OLD_PID", std::process::id().to_string())
            .env("SP_NEW_APP", staged_path)
            .env("SP_TARGET_APP", &target_app)
            .env("SP_RESULT_FILE", &result_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("启动更新脚本失败: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        if !staged_path.is_file() {
            return Err(format!("待更新文件不存在: {}", staged_path.display()));
        }
        let target = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {e}"))?;
        let target_dir = target.parent().ok_or("当前程序路径无父目录")?;

        let probe = target_dir.join(format!(".sp-update-probe-{}.tmp", std::process::id()));
        fs::write(&probe, b"ok")
            .map_err(|e| format!("当前程序所在目录不可写（{e}），请先点「安装到本机」再更新"))?;
        let _ = fs::remove_file(&probe);

        let stage_dir = staged_path.parent().ok_or("更新暂存路径无效")?;
        let result_file = stage_dir.join("apply-result.txt");
        let _ = fs::remove_file(&result_file);

        let mut st = read_update_state();
        st.pending_version = new_version.to_string();
        st.previous_version = env!("CARGO_PKG_VERSION").to_string();
        write_update_state(&st);

        let readme_src = stage_dir.join("README-Windows.md");
        let b64 = base64_utf16le(update_apply_script());
        quiet_command("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-EncodedCommand",
                &b64,
            ])
            .env("SP_OLD_PID", std::process::id().to_string())
            .env("SP_NEW_EXE", staged_path)
            .env("SP_TARGET_EXE", &target)
            .env("SP_RESULT_FILE", &result_file)
            .env("SP_README_SRC", &readme_src)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("启动更新程序失败: {e}"))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (staged_path, new_version);
        Err("当前系统暂不支持应用内自动更新".to_string())
    }
}

/// After a restart, returns a one-time status message if a self-update just ran.
pub fn take_post_update_notice() -> Option<String> {
    take_post_update_notice_at(&platform::support_dir(), env!("CARGO_PKG_VERSION"))
}

pub fn take_post_update_notice_at(support_dir: &Path, current_version: &str) -> Option<String> {
    let mut st = read_update_state_from(support_dir);
    if st.pending_version.is_empty() {
        return None;
    }
    let pending = st.pending_version.clone();
    let prev = st.previous_version.clone();
    st.pending_version.clear();
    st.previous_version.clear();
    write_update_state_to(support_dir, &st);
    if pending.trim_start_matches('v') == current_version.trim_start_matches('v') {
        if cfg!(target_os = "windows") {
            Some(format!("已自动更新到 v{current_version}（mihomo 内核未受影响）"))
        } else {
            Some(format!("已自动更新到 v{current_version}"))
        }
    } else {
        let res_hint = fs::read_dir(support_dir.join("updates"))
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.join("apply-result.txt").is_file())
            .filter_map(|p| fs::read_to_string(p.join("apply-result.txt")).ok())
            .map(|s| strip_utf8_bom(&s).trim().trim_start_matches("ERR: ").to_string())
            .last();
        Some(match res_hint {
            Some(msg) if !msg.is_empty() => {
                format!("上次自动更新未完成（当前仍为 v{current_version}）：{msg}")
            }
            _ => format!("上次从 v{prev} 更新到 {pending} 未完成，可在「检查更新」中重试"),
        })
    }
}

/// Opens an external https URL in the user's default browser without a console flash.
pub fn open_external_url(url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(url).map_err(|e| format!("无效链接: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("仅允许打开 https 链接".to_string());
    }
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open")
        .arg(url)
        .status()
        .map_err(|e| format!("打开浏览器失败: {e}"))?;
    #[cfg(target_os = "windows")]
    {
        quiet_command("explorer.exe")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("打开浏览器失败: {e}"))?;
        return Ok(());
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let status = std::process::Command::new("xdg-open")
        .arg(url)
        .status()
        .map_err(|e| format!("打开浏览器失败: {e}"))?;
    #[cfg(not(target_os = "windows"))]
    if status.success() {
        Ok(())
    } else {
        Err("浏览器打开链接失败".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use zip::write::SimpleFileOptions;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prerelease() {
        assert!(version_is_newer("v0.3.5", "0.3.4"));
        assert!(version_is_newer("0.4.0", "0.3.9"));
        assert!(version_is_newer("1.0.0", "0.9.9"));
        assert!(version_is_newer("v0.3.4", "0.3.4-rc.1"));
        assert!(!version_is_newer("v0.3.4", "0.3.4"));
        assert!(!version_is_newer("0.3.4-rc.2", "0.3.4"));
        assert!(version_is_newer("0.3.4-rc.10", "0.3.4-rc.2"));
        assert!(version_is_newer("0.3.4-beta", "0.3.4-alpha"));
        assert!(!version_is_newer("not-a-version", "0.3.4"));
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        let long = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256_hex(&long),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn parses_github_release_asset_and_digest() {
        let body = br#"{
            "tag_name": "v0.3.5",
            "html_url": "https://github.com/B1anker/surge-pilot/releases/tag/v0.3.5",
            "assets": [
                {"name": "Surge-Pilot-0.3.5-macos-arm64.dmg", "browser_download_url": "https://github.com/x/a.dmg", "size": 10},
                {
                    "name": "Surge-Pilot-0.3.5-windows-x86_64.zip",
                    "browser_download_url": "https://github.com/B1anker/surge-pilot/releases/download/v0.3.5/Surge-Pilot-0.3.5-windows-x86_64.zip",
                    "size": 25000000,
                    "digest": "sha256:BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
                }
            ]
        }"#;
        let info = parse_windows_release_json(body).unwrap();
        assert_eq!(info.version, "0.3.5");
        assert_eq!(info.asset_name, "Surge-Pilot-0.3.5-windows-x86_64.zip");
        assert_eq!(info.asset_size, 25000000);
        assert_eq!(
            info.sha256.as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );

        // Fallback fuzzy match when exact filename differs.
        let fuzzy = br#"{
            "tag_name": "v0.3.6",
            "assets": [{"name": "custom-windows-x64-build.zip", "browser_download_url": "https://github.com/x/y.zip", "size": 5}]
        }"#;
        let info2 = parse_windows_release_json(fuzzy).unwrap();
        assert_eq!(info2.asset_name, "custom-windows-x64-build.zip");

        let missing = br#"{"tag_name": "v0.3.6", "assets": []}"#;
        assert!(parse_windows_release_json(missing).is_err());
    }

    fn build_test_zip(exe_bytes: &[u8], with_readme: bool) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zw.start_file("surge-pilot.exe", opts).unwrap();
            zw.write_all(exe_bytes).unwrap();
            if with_readme {
                zw.start_file("README-Windows.md", opts).unwrap();
                zw.write_all(b"# Surge Pilot").unwrap();
            }
            zw.finish().unwrap();
        }
        buf
    }

    #[test]
    fn extracts_valid_pe_exe_from_zip() {
        let mut fake_pe = b"MZ".to_vec();
        fake_pe.resize(2048, 0x5A);
        let zip_bytes = build_test_zip(&fake_pe, true);
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("update.zip");
        fs::write(&zip_path, &zip_bytes).unwrap();
        let out = dir.path().join("extracted");
        let exe = extract_app_zip(&zip_path, &out).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), fake_pe);
        assert!(out.join("README-Windows.md").is_file());
    }

    #[test]
    fn rejects_zip_without_valid_exe() {
        let zip_bytes = build_test_zip(b"not a pe file at all, definitely not MZ header ...", false);
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("bad.zip");
        fs::write(&zip_path, &zip_bytes).unwrap();
        assert!(extract_app_zip(&zip_path, &dir.path().join("out")).is_err());

        // Zip without surge-pilot.exe at all
        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            zw.start_file("evil.bat", SimpleFileOptions::default()).unwrap();
            zw.write_all(b"echo nope").unwrap();
            zw.finish().unwrap();
        }
        let zip2 = dir.path().join("noexe.zip");
        fs::write(&zip2, &buf).unwrap();
        assert!(extract_app_zip(&zip2, &dir.path().join("out2")).is_err());
    }

    #[test]
    fn post_update_notice_reports_success_and_failure_once() {
        let dir = tempfile::tempdir().unwrap();
        let st = UpdateState {
            last_check_unix: 100,
            pending_version: "0.3.5".into(),
            previous_version: "0.3.4".into(),
        };
        write_update_state_to(dir.path(), &st);
        let ok = take_post_update_notice_at(dir.path(), "0.3.5");
        assert!(ok.as_deref().is_some_and(|s| s.contains("已自动更新到 v0.3.5")));
        assert!(take_post_update_notice_at(dir.path(), "0.3.5").is_none());

        let st2 = UpdateState {
            last_check_unix: 100,
            pending_version: "0.3.6".into(),
            previous_version: "0.3.4".into(),
        };
        write_update_state_to(dir.path(), &st2);
        let fail = take_post_update_notice_at(dir.path(), "0.3.4");
        assert!(fail.as_deref().is_some_and(|s| s.contains("未完成")));
    }

    #[test]
    fn strips_utf8_bom_from_powershell_outfile() {
        assert_eq!(strip_utf8_bom("\u{feff}OK\r\n").trim(), "OK");
        assert_eq!(strip_utf8_bom("OK"), "OK");
    }

    #[test]
    fn updater_script_uses_env_paths_and_relaunch() {
        let s = update_apply_script();
        assert!(s.contains("SP_OLD_PID") && s.contains("SP_NEW_EXE") && s.contains("SP_TARGET_EXE"));
        assert!(s.contains("Start-Process") && s.contains("Copy-Item"));
    }

    #[test]
    fn parses_macos_release_asset_and_digest() {
        let body = br#"{
            "tag_name": "v0.3.9",
            "html_url": "https://github.com/B1anker/surge-pilot/releases/tag/v0.3.9",
            "assets": [
                {"name": "Surge-Pilot-0.3.9-windows-x86_64.zip", "browser_download_url": "https://github.com/x/w.zip", "size": 10},
                {
                    "name": "Surge-Pilot-0.3.9-macos-arm64.dmg",
                    "browser_download_url": "https://github.com/B1anker/surge-pilot/releases/download/v0.3.9/Surge-Pilot-0.3.9-macos-arm64.dmg",
                    "size": 14000000,
                    "digest": "sha256:BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
                }
            ]
        }"#;
        let info = parse_macos_release_json(body).unwrap();
        assert_eq!(info.version, "0.3.9");
        assert_eq!(info.asset_name, "Surge-Pilot-0.3.9-macos-arm64.dmg");
        assert_eq!(info.asset_size, 14000000);
        assert_eq!(
            info.sha256.as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );

        let missing = br#"{"tag_name": "v0.3.9", "assets": [{"name": "Surge-Pilot-0.3.9-windows-x86_64.zip", "browser_download_url": "https://github.com/x/w.zip", "size": 10}]}"#;
        assert!(parse_macos_release_json(missing).is_err());
    }

    #[test]
    fn resolves_macos_app_bundle_from_exe_path() {
        assert_eq!(
            current_macos_app_bundle(Path::new(
                "/Applications/Surge Pilot.app/Contents/MacOS/surge-pilot"
            )),
            Some(PathBuf::from("/Applications/Surge Pilot.app"))
        );
        assert_eq!(
            current_macos_app_bundle(Path::new("/Users/me/code/target/debug/surge-pilot")),
            None
        );
    }

    #[test]
    fn macos_updater_script_uses_env_paths_and_relaunch() {
        let s = macos_update_apply_script();
        assert!(s.contains("SP_OLD_PID") && s.contains("SP_NEW_APP") && s.contains("SP_TARGET_APP"));
        assert!(s.contains("ditto") && s.contains("open -n"));
    }
}

