use super::resources::{format_relative_time, format_unix_local, now_unix_secs};
use super::{SURGE_CLI_PATH, has_surge_cli, support};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const META_FILE: &str = ".surge-pilot-meta.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupKind {
    Manual,
    RulesAuto,
    HostAuto,
    PreRestore,
    Named,
}

impl BackupKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "手动快照",
            Self::RulesAuto => "规则自动",
            Self::HostAuto => "Host 自动",
            Self::PreRestore => "还原前保护",
            Self::Named => "命名快照",
        }
    }

    pub fn is_auto(self) -> bool {
        matches!(self, Self::RulesAuto | Self::HostAuto)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupFileEntry {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub is_dir: bool,
    pub is_restorable: bool,
}

#[derive(Clone, Debug)]
pub struct BackupEntry {
    pub name: String,
    pub display_title: String,
    pub kind: BackupKind,
    pub path: PathBuf,
    pub created_at_ts: u64,
    pub created_at_full: String,
    pub file_count: usize,
    pub total_size_bytes: u64,
    pub files: Vec<BackupFileEntry>,
    pub rule_count: Option<usize>,
    pub host_count: Option<usize>,
    pub note: String,
    pub is_managed_dir: bool,
}

impl BackupEntry {
    pub fn relative_time_label(&self, now_ts: u64) -> String {
        if self.created_at_ts == 0 {
            return "未知".to_string();
        }
        format_relative_time(Some(self.created_at_ts), now_ts, false)
    }

    pub fn content_summary(&self) -> String {
        match (self.rule_count, self.host_count) {
            (Some(r), Some(h)) => format!("{r} 规则 · {h} Host"),
            (Some(r), None) => format!("{r} 条规则 · {} 文件", self.file_count),
            (None, Some(h)) => format!("{h} 条 Host"),
            (None, None) => format!("{} 个文件", self.file_count),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffFileStatus {
    Identical,
    Modified,
    OnlyInBackup,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupFileDiff {
    pub file_name: String,
    pub status: DiffFileStatus,
    pub added: usize,
    pub removed: usize,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackupInspection {
    pub files: Vec<BackupFileDiff>,
    pub total_added: usize,
    pub total_removed: usize,
    pub changed_files: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreSummary {
    pub restored_files: Vec<String>,
    pub safety_backup_name: String,
    pub reloaded_surge: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct BackupMeta {
    #[serde(default)]
    note: String,
}

pub(crate) fn surge_profiles_dir() -> PathBuf {
    if super::mihomo::is_mihomo_backend() {
        return super::mihomo::config_dir();
    }
    crate::platform::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Library/Application Support/Surge/Profiles")
}

pub(crate) fn managed_backups_dir() -> PathBuf {
    support().join("backups")
}

pub fn list_backups() -> Vec<BackupEntry> {
    let managed = managed_backups_dir();
    let legacy = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("backups");
    let mut dirs = vec![(managed.clone(), true)];
    if legacy != managed {
        dirs.push((legacy, false));
    }
    list_backups_in_dirs(&dirs)
}

pub(crate) fn list_backups_in_dirs(dirs: &[(PathBuf, bool)]) -> Vec<BackupEntry> {
    let mut list = Vec::new();
    let mut seen_paths = HashSet::new();

    for (dir, is_managed) in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let key = p.canonicalize().unwrap_or_else(|_| p.clone());
            if !seen_paths.insert(key) {
                continue;
            }
            list.push(inspect_backup_dir(&p, *is_managed));
        }
    }

    // Sort by actual creation timestamp descending (newest first), tie-break by name descending.
    list.sort_by(|a, b| {
        b.created_at_ts
            .cmp(&a.created_at_ts)
            .then_with(|| b.name.cmp(&a.name))
    });
    list
}

fn classify_backup(name: &str) -> (BackupKind, Option<u64>, String) {
    if let Some(rest) = name.strip_prefix("Profiles_snapshot_") {
        let ts = rest.parse::<u64>().ok();
        return (BackupKind::Manual, ts, "手动全量快照".to_string());
    }
    if let Some(rest) = name.strip_prefix("Rules_") {
        let ts = rest
            .parse::<u128>()
            .ok()
            .map(|ns| (ns / 1_000_000_000) as u64);
        return (BackupKind::RulesAuto, ts, "规则发布前自动备份".to_string());
    }
    if let Some(rest) = name.strip_prefix("Host_") {
        let ts = rest
            .parse::<u128>()
            .ok()
            .map(|ns| (ns / 1_000_000_000) as u64);
        return (BackupKind::HostAuto, ts, "Host 发布前自动备份".to_string());
    }
    if let Some(rest) = name.strip_prefix("PreRestore_") {
        let ts = rest
            .parse::<u128>()
            .ok()
            .map(|ns| (ns / 1_000_000_000) as u64);
        return (BackupKind::PreRestore, ts, "还原前自动保护快照".to_string());
    }
    let clean = name
        .split('_')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(name);
    (BackupKind::Named, None, clean.to_string())
}

fn is_restorable_filename(name: &str) -> bool {
    if name.starts_with('.') || name.ends_with(".bak") {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".dconf")
        || lower.ends_with(".sgmodule")
        || lower.ends_with(".conf")
        || lower.ends_with(".list")
        || lower.ends_with(".yaml")
        || lower.ends_with(".yml")
}

fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(path) else {
        return 0;
    };
    let mut sum = 0u64;
    for e in rd.flatten() {
        let p = e.path();
        if let Ok(meta) = fs::symlink_metadata(&p) {
            if meta.is_file() {
                sum = sum.saturating_add(meta.len());
            } else if meta.is_dir() {
                sum = sum.saturating_add(dir_size_bytes(&p));
            }
        }
    }
    sum
}

fn count_rules_in_file(path: &Path) -> Option<usize> {
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);
    let mut in_rules = false;
    let mut count = 0usize;
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_rules = trimmed.eq_ignore_ascii_case("[Rule]");
            continue;
        }
        if !in_rules {
            continue;
        }
        let body = trimmed
            .strip_prefix("# surge-pilot-disabled: ")
            .unwrap_or(trimmed);
        if body.starts_with('#') {
            continue;
        }
        let kw = body.split(',').next().unwrap_or("").trim();
        if matches!(
            kw.to_ascii_uppercase().as_str(),
            "DOMAIN-SUFFIX" | "DOMAIN" | "DOMAIN-KEYWORD" | "PROCESS-NAME"
        ) {
            count += 1;
        }
    }
    Some(count)
}

fn count_hosts_in_file(path: &Path) -> Option<usize> {
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);
    let mut in_host = false;
    let mut count = 0usize;
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_host = trimmed.eq_ignore_ascii_case("[Host]");
            continue;
        }
        if !in_host {
            continue;
        }
        let body = trimmed.strip_prefix("# pilot-off: ").unwrap_or(trimmed);
        if body.starts_with('#') {
            continue;
        }
        if body.contains('=') {
            count += 1;
        }
    }
    Some(count)
}

fn inspect_backup_dir(path: &Path, is_managed_dir: bool) -> BackupEntry {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("backup")
        .to_string();
    let (kind, parsed_ts, default_title) = classify_backup(&name);

    let dir_mtime = fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let created_at_ts = parsed_ts.unwrap_or(dir_mtime);
    let created_at_full = if created_at_ts > 0 {
        format_unix_local(created_at_ts)
    } else {
        "未知时间".to_string()
    };

    let note = fs::read_to_string(path.join(META_FILE))
        .ok()
        .and_then(|s| serde_json::from_str::<BackupMeta>(&s).ok())
        .map(|m| m.note.trim().to_string())
        .unwrap_or_default();

    let display_title = if !note.is_empty() {
        note.clone()
    } else {
        default_title
    };

    let mut files = Vec::new();
    let mut total_size_bytes = 0u64;
    let mut rule_sum = 0usize;
    let mut saw_rule_file = false;
    let mut host_count = None;

    if let Ok(rd) = fs::read_dir(path) {
        for entry in rd.flatten() {
            let fp = entry.path();
            let fname = entry.file_name().to_str().unwrap_or("").to_string();
            if fname.is_empty() || fname == META_FILE || fname == ".DS_Store" {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&fp) else {
                continue;
            };
            let is_dir = meta.is_dir();
            let size_bytes = if is_dir {
                dir_size_bytes(&fp)
            } else {
                meta.len()
            };
            total_size_bytes = total_size_bytes.saturating_add(size_bytes);

            if !is_dir {
                let lower = fname.to_ascii_lowercase();
                if fname == "SurgePilot.dconf" || fname == "SurgePilot.sgmodule" {
                    if let Some(c) = count_rules_in_file(&fp) {
                        rule_sum += c;
                        saw_rule_file = true;
                    }
                } else if fname == "SurgePilot-Host.dconf" {
                    host_count = count_hosts_in_file(&fp);
                } else if lower.ends_with(".yaml") || lower.ends_with(".yml") {
                    if let Ok(text) = fs::read_to_string(&fp) {
                        let tpl = super::mihomo::yaml::parse_mihomo_rules_template(&text);
                        if tpl.has_rules_header {
                            rule_sum += tpl.baseline.len();
                            saw_rule_file = true;
                        }
                        let h = super::mihomo::yaml::parse_mihomo_hosts(&text).len();
                        if h > 0 {
                            host_count = Some(host_count.unwrap_or(0) + h);
                        }
                    }
                }
            }

            files.push(BackupFileEntry {
                is_restorable: !is_dir && is_restorable_filename(&fname),
                name: fname,
                path: fp,
                size_bytes,
                is_dir,
            });
        }
    }

    // Prioritize primary SurgePilot config files at the top of the file list
    files.sort_by(|a, b| {
        file_priority(&a.name)
            .cmp(&file_priority(&b.name))
            .then_with(|| a.is_dir.cmp(&b.is_dir))
            .then_with(|| a.name.cmp(&b.name))
    });

    let file_count = files.len();

    BackupEntry {
        name,
        display_title,
        kind,
        path: path.to_path_buf(),
        created_at_ts,
        created_at_full,
        file_count,
        total_size_bytes,
        files,
        rule_count: saw_rule_file.then_some(rule_sum),
        host_count,
        note,
        is_managed_dir,
    }
}

fn file_priority(name: &str) -> u8 {
    match name {
        "SurgePilot.dconf" => 0,
        "SurgePilot-Host.dconf" => 1,
        "SurgePilot.sgmodule" => 2,
        n if n.ends_with(".conf") => 3,
        n if n.ends_with(".list") => 4,
        _ => 5,
    }
}

pub fn create_surge_backup_with_note(note: &str) -> Result<String, String> {
    let src = surge_profiles_dir();
    if !src.is_dir() {
        return Err("未找到 Surge Profiles 目录".to_string());
    }
    let backups_root = managed_backups_dir();
    create_backup_from_dir(&src, &backups_root, note)
}

pub(crate) fn create_backup_from_dir(
    src_profiles: &Path,
    backups_root: &Path,
    note: &str,
) -> Result<String, String> {
    let ts = now_unix_secs();
    let mut name = format!("Profiles_snapshot_{ts}");
    let mut dst = backups_root.join(&name);
    if dst.exists() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        name = format!("Profiles_snapshot_{ts}_{nanos}");
        dst = backups_root.join(&name);
    }

    crate::platform::create_private_dir(&dst, true)
        .map_err(|e| format!("创建快照目录失败: {e}"))?;

    if let Err(e) = crate::platform::copy_dir_recursive(src_profiles, &dst) {
        let _ = fs::remove_dir_all(&dst);
        return Err(format!("复制备份失败: {e}"));
    }

    let trimmed_note = note.trim();
    if !trimmed_note.is_empty() {
        let meta = BackupMeta {
            note: trimmed_note.to_string(),
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&meta) {
            let _ = fs::write(dst.join(META_FILE), bytes);
        }
    }

    Ok(name)
}

/// Computes a unified diff between the snapshot's primary text files and the current live Profiles directory.
pub fn diff_backup_against_live(
    backup: &BackupEntry,
    active_profile_name: &str,
    mask_secrets: bool,
) -> BackupInspection {
    diff_backup_against_dir(
        backup,
        &surge_profiles_dir(),
        active_profile_name,
        mask_secrets,
    )
}

pub(crate) fn diff_backup_against_dir(
    backup: &BackupEntry,
    live_profiles_dir: &Path,
    active_profile_name: &str,
    mask_secrets: bool,
) -> BackupInspection {
    let mut inspection = BackupInspection::default();
    let active_conf = format!("{active_profile_name}.conf");

    for f in &backup.files {
        if f.is_dir || !f.is_restorable {
            continue;
        }
        // In full Profiles snapshots, prioritize SurgePilot files and active profile to keep Diff focused
        if backup.kind == BackupKind::Manual
            && f.name != "SurgePilot.dconf"
            && f.name != "SurgePilot-Host.dconf"
            && f.name != "SurgePilot.sgmodule"
            && f.name != active_conf
        {
            continue;
        }

        let Ok(snap_raw) = fs::read_to_string(&f.path) else {
            continue;
        };
        let snap_text = if mask_secrets {
            mask_sensitive_text(&snap_raw)
        } else {
            snap_raw
        };

        let live_path = live_profiles_dir.join(&f.name);
        let Ok(live_raw) = fs::read_to_string(&live_path) else {
            let lines: Vec<DiffLine> = snap_text
                .lines()
                .take(80)
                .map(|l| DiffLine {
                    kind: DiffLineKind::Added,
                    text: l.to_string(),
                })
                .collect();
            let added = snap_text.lines().count();
            inspection.total_added += added;
            inspection.changed_files += 1;
            inspection.files.push(BackupFileDiff {
                file_name: f.name.clone(),
                status: DiffFileStatus::OnlyInBackup,
                added,
                removed: 0,
                lines,
            });
            continue;
        };
        let live_text = if mask_secrets {
            mask_sensitive_text(&live_raw)
        } else {
            live_raw
        };

        if snap_text == live_text {
            inspection.files.push(BackupFileDiff {
                file_name: f.name.clone(),
                status: DiffFileStatus::Identical,
                added: 0,
                removed: 0,
                lines: Vec::new(),
            });
            continue;
        }

        // Compute diff: live -> snapshot (so '+' shows what restoring this snapshot adds, '-' shows what it removes)
        let (lines, added, removed) = compute_line_diff(&live_text, &snap_text, 2);
        inspection.total_added += added;
        inspection.total_removed += removed;
        inspection.changed_files += 1;
        inspection.files.push(BackupFileDiff {
            file_name: f.name.clone(),
            status: DiffFileStatus::Modified,
            added,
            removed,
            lines,
        });
    }

    // Put modified files before identical files
    inspection.files.sort_by_key(|f| match f.status {
        DiffFileStatus::Modified => 0u8,
        DiffFileStatus::OnlyInBackup => 1u8,
        DiffFileStatus::Identical => 2u8,
    });

    inspection
}

/// Compact LCS line diff with surrounding context lines (for config files up to ~1,000 lines).
fn compute_line_diff(
    from_text: &str,
    to_text: &str,
    context_radius: usize,
) -> (Vec<DiffLine>, usize, usize) {
    let a: Vec<&str> = from_text.lines().collect();
    let b: Vec<&str> = to_text.lines().collect();

    // Trim common prefix & suffix so LCS matrix stays tiny even for large configs
    let mut prefix = 0usize;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < (a.len() - prefix)
        && suffix < (b.len() - prefix)
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let a_mid = &a[prefix..a.len() - suffix];
    let b_mid = &b[prefix..b.len() - suffix];

    let mut raw: Vec<DiffLine> = Vec::new();
    for line in &a[..prefix] {
        raw.push(DiffLine {
            kind: DiffLineKind::Context,
            text: (*line).to_string(),
        });
    }

    let mut added = 0usize;
    let mut removed = 0usize;

    // Guard quadratic memory for abnormally large files (> 1200 differing lines)
    if a_mid.len().saturating_mul(b_mid.len()) > 1_000_000 {
        for line in a_mid {
            removed += 1;
            raw.push(DiffLine {
                kind: DiffLineKind::Removed,
                text: (*line).to_string(),
            });
        }
        for line in b_mid {
            added += 1;
            raw.push(DiffLine {
                kind: DiffLineKind::Added,
                text: (*line).to_string(),
            });
        }
    } else {
        let m = a_mid.len();
        let n = b_mid.len();
        let mut dp = vec![vec![0u32; n + 1]; m + 1];
        for i in (0..m).rev() {
            for j in (0..n).rev() {
                dp[i][j] = if a_mid[i] == b_mid[j] {
                    dp[i + 1][j + 1] + 1
                } else {
                    dp[i + 1][j].max(dp[i][j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < m && j < n {
            if a_mid[i] == b_mid[j] {
                raw.push(DiffLine {
                    kind: DiffLineKind::Context,
                    text: a_mid[i].to_string(),
                });
                i += 1;
                j += 1;
            } else if dp[i + 1][j] >= dp[i][j + 1] {
                removed += 1;
                raw.push(DiffLine {
                    kind: DiffLineKind::Removed,
                    text: a_mid[i].to_string(),
                });
                i += 1;
            } else {
                added += 1;
                raw.push(DiffLine {
                    kind: DiffLineKind::Added,
                    text: b_mid[j].to_string(),
                });
                j += 1;
            }
        }
        while i < m {
            removed += 1;
            raw.push(DiffLine {
                kind: DiffLineKind::Removed,
                text: a_mid[i].to_string(),
            });
            i += 1;
        }
        while j < n {
            added += 1;
            raw.push(DiffLine {
                kind: DiffLineKind::Added,
                text: b_mid[j].to_string(),
            });
            j += 1;
        }
    }

    for line in &a[a.len() - suffix..] {
        raw.push(DiffLine {
            kind: DiffLineKind::Context,
            text: (*line).to_string(),
        });
    }

    // Keep only changed lines and `context_radius` surrounding context lines
    let mut keep = vec![false; raw.len()];
    for (idx, item) in raw.iter().enumerate() {
        if item.kind != DiffLineKind::Context {
            let start = idx.saturating_sub(context_radius);
            let end = (idx + context_radius + 1).min(raw.len());
            for slot in &mut keep[start..end] {
                *slot = true;
            }
        }
    }

    let mut compact = Vec::new();
    let mut skipped_prev = false;
    for (idx, item) in raw.into_iter().enumerate() {
        if keep[idx] {
            if skipped_prev && !compact.is_empty() {
                compact.push(DiffLine {
                    kind: DiffLineKind::Context,
                    text: "···".to_string(),
                });
            }
            compact.push(item);
            skipped_prev = false;
        } else {
            skipped_prev = true;
        }
    }

    (compact, added, removed)
}

pub fn read_backup_file_preview(
    path: &Path,
    mask_secrets: bool,
    max_lines: usize,
) -> Result<(Vec<String>, usize), String> {
    let file = File::open(path).map_err(|e| format!("无法读取文件: {e}"))?;
    let reader = BufReader::new(file);
    let mut total = 0usize;
    let mut lines = Vec::new();
    for line in reader.lines().map_while(Result::ok) {
        total += 1;
        if lines.len() < max_lines {
            lines.push(if mask_secrets {
                mask_sensitive_line(&line)
            } else {
                line
            });
        }
    }
    Ok((lines, total))
}

fn mask_sensitive_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        out.push_str(&mask_sensitive_line(line));
        out.push('\n');
    }
    out
}

fn mask_sensitive_line(line: &str) -> String {
    let mut out = line.to_string();
    for key in [
        "obfs-password=",
        "password=",
        "passwd=",
        "psk=",
        "secret=",
        "token=",
    ] {
        let lower = out.to_ascii_lowercase();
        if let Some(pos) = lower.find(key) {
            let start = pos + key.len();
            let end = out[start..]
                .find([',', ' ', '\t'])
                .map(|i| start + i)
                .unwrap_or(out.len());
            if end > start {
                out.replace_range(start..end, "***");
            }
        }
    }
    if out.contains("://") {
        let mut res = String::with_capacity(out.len());
        let bytes = out.as_bytes();
        let lower = out.to_ascii_lowercase();
        let mut i = 0;
        while i < bytes.len() {
            let rest = &lower[i..];
            let scheme = [("https://", 8), ("http://", 7)]
                .into_iter()
                .find(|(p, _)| rest.starts_with(p))
                .map(|(_, n)| n);
            let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if let (Some(n), true) = (scheme, boundary) {
                let mut end = i + n;
                while end < bytes.len()
                    && !matches!(bytes[end], b' ' | b'\t' | b',' | b'"' | b'\'' | b'(' | b')')
                {
                    end += 1;
                }
                let raw_url = &out[i..end];
                if let Ok(u) = url::Url::parse(raw_url) {
                    res.push_str(&format!("{}/…", u.origin().ascii_serialization()));
                } else {
                    res.push_str("<私有链接>");
                }
                i = end;
                continue;
            }
            let ch = out[i..].chars().next().unwrap();
            res.push(ch);
            i += ch.len_utf8();
        }
        return res;
    }
    out
}

/// Safely restores a backup snapshot into Surge Profiles:
/// 1. Saves current live files into a `PreRestore_<nanos>` safety snapshot first.
/// 2. Atomically writes each restored file via NamedTempFile::persist.
/// 3. Validates & reloads Surge via `surge-cli`; rolls back automatically on failure.
pub fn restore_backup_to_live(
    backup: &BackupEntry,
    active_profile_name: &str,
) -> Result<RestoreSummary, String> {
    let profiles = surge_profiles_dir();
    let backups_root = managed_backups_dir();
    restore_backup_into_dir(backup, &profiles, &backups_root, active_profile_name, true)
}

pub(crate) fn restore_backup_into_dir(
    backup: &BackupEntry,
    profiles_dir: &Path,
    backups_root: &Path,
    active_profile_name: &str,
    run_cli_reload: bool,
) -> Result<RestoreSummary, String> {
    if !backup.path.is_dir() {
        return Err("快照目录不存在".to_string());
    }
    if !profiles_dir.is_dir() {
        return Err("未找到 Surge Profiles 目录".to_string());
    }

    let active_conf = format!("{active_profile_name}.conf");
    let targets: Vec<&BackupFileEntry> = backup
        .files
        .iter()
        .filter(|f| {
            !f.is_dir
                && f.is_restorable
                && (backup.kind != BackupKind::Manual
                    || f.name == "SurgePilot.dconf"
                    || f.name == "SurgePilot-Host.dconf"
                    || f.name == "SurgePilot.sgmodule"
                    || f.name == active_conf)
        })
        .collect();

    if targets.is_empty() {
        return Err("该快照中没有可还原的配置文件".to_string());
    }

    // 1. Always create a pre-restore safety snapshot of current live files
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let safety_name = format!("PreRestore_{nanos}");
    let safety_dir = backups_root.join(&safety_name);
    crate::platform::create_private_dir(&safety_dir, true)
        .map_err(|e| format!("无法创建还原前保护快照: {e}"))?;

    let mut original_bytes: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
    for f in &targets {
        let live_path = profiles_dir.join(&f.name);
        let prev = fs::read(&live_path).ok();
        if let Some(ref bytes) = prev {
            fs::write(safety_dir.join(&f.name), bytes)
                .map_err(|e| format!("写入保护快照失败: {e}"))?;
        }
        original_bytes.push((live_path, prev));
    }

    // 2. Atomically write each snapshot file into live Profiles directory
    let mut restored_files = Vec::new();
    let write_res: Result<(), String> = (|| {
        for f in &targets {
            let bytes = fs::read(&f.path).map_err(|e| format!("读取快照 {} 失败: {e}", f.name))?;
            let live_path = profiles_dir.join(&f.name);
            atomic_write(&live_path, &bytes)?;
            restored_files.push(f.name.clone());
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        rollback_files(&original_bytes);
        return Err(err);
    }

    // 3. Validate and reload via live backend (mihomo HTTP API or surge-cli)
    let mut reloaded_surge = false;
    if run_cli_reload && super::mihomo::is_mihomo_backend() {
        let cfg_path = super::mihomo::config_file_path();
        if super::mihomo::is_api_reachable() && cfg_path.is_file() {
            match super::mihomo::reload_config(&cfg_path) {
                Ok(()) => reloaded_surge = true,
                Err(msg) => {
                    rollback_files(&original_bytes);
                    let _ = super::mihomo::reload_config(&cfg_path);
                    return Err(format!("mihomo 重载失败，已自动回滚：{msg}"));
                }
            }
        }
    } else if run_cli_reload && has_surge_cli() {
        let conf_path = profiles_dir.join(&active_conf);
        if conf_path.is_file() {
            let check = Command::new(SURGE_CLI_PATH)
                .arg("--check")
                .arg(&conf_path)
                .output();
            if let Ok(out) = check {
                if !out.status.success() {
                    rollback_files(&original_bytes);
                    let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    return Err(format!(
                        "还原后配置校验未通过，已自动回滚：{}",
                        if msg.is_empty() { "syntax error" } else { &msg }
                    ));
                }
            }
        }
        let reload = Command::new(SURGE_CLI_PATH).arg("reload").output();
        match reload {
            Ok(out) if out.status.success() => reloaded_surge = true,
            Ok(out) => {
                rollback_files(&original_bytes);
                let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(format!(
                    "Surge 重载失败，已自动回滚：{}",
                    if msg.is_empty() {
                        "reload failed"
                    } else {
                        &msg
                    }
                ));
            }
            Err(e) => {
                rollback_files(&original_bytes);
                return Err(format!("无法调用 surge-cli 重载，已自动回滚: {e}"));
            }
        }
    }

    Ok(RestoreSummary {
        restored_files,
        safety_backup_name: safety_name,
        reloaded_surge,
    })
}

pub(crate) fn atomic_write(dst: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = dst.parent().ok_or_else(|| "目标路径无效".to_string())?;
    let mut tmp =
        tempfile::NamedTempFile::new_in(dir).map_err(|e| format!("创建临时文件失败: {e}"))?;
    tmp.write_all(bytes)
        .map_err(|e| format!("写入临时文件失败: {e}"))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| format!("落盘失败: {e}"))?;
    tmp.persist(dst)
        .map_err(|e| format!("原子替换 {} 失败: {}", dst.display(), e.error))?;
    Ok(())
}

pub(crate) fn rollback_files(originals: &[(PathBuf, Option<Vec<u8>>)]) {
    for (path, prev) in originals {
        match prev {
            Some(bytes) => {
                let _ = atomic_write(path, bytes);
            }
            None => {
                let _ = fs::remove_file(path);
            }
        }
    }
}

pub fn delete_backup(backup: &BackupEntry) -> Result<(), String> {
    delete_backup_in_root(backup, &managed_backups_dir())
}

pub(crate) fn delete_backup_in_root(backup: &BackupEntry, root: &Path) -> Result<(), String> {
    if !backup.is_managed_dir {
        return Err("仅允许删除 Surge Pilot 托管备份目录下的快照".to_string());
    }
    let root_canon = root
        .canonicalize()
        .map_err(|_| "托管备份目录不存在".to_string())?;
    let target_canon = backup
        .path
        .canonicalize()
        .map_err(|_| "快照目录不存在".to_string())?;
    if target_canon.parent() != Some(root_canon.as_path()) {
        return Err("安全校验拦截：目标不在托管备份目录内".to_string());
    }
    fs::remove_dir_all(&target_canon).map_err(|e| format!("删除快照失败: {e}"))
}

/// Removes old auto-generated backups (`Rules_*` and `Host_*`), keeping the newest `keep_latest`
/// auto-backups while NEVER touching manual, named, or pre-restore snapshots.
pub fn prune_old_auto_backups(keep_latest: usize) -> Result<usize, String> {
    prune_old_auto_backups_in_root(&managed_backups_dir(), keep_latest)
}

pub(crate) fn prune_old_auto_backups_in_root(
    root: &Path,
    keep_latest: usize,
) -> Result<usize, String> {
    let all = list_backups_in_dirs(&[(root.to_path_buf(), true)]);
    let mut kept_auto = 0usize;
    let mut removed = 0usize;
    for entry in &all {
        if !entry.kind.is_auto() {
            continue;
        }
        if kept_auto < keep_latest {
            kept_auto += 1;
            continue;
        }
        delete_backup_in_root(entry, root)?;
        removed += 1;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_by_real_timestamp_not_alphabetical_prefix() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        // Rules_ has 'R' > 'P', but Profiles_snapshot is NEWER in timestamp!
        let old_rules = root.join("Rules_1797595680000000000");
        let newer_manual = root.join("Profiles_snapshot_1797610745");
        let oldest_host = root.join("Host_1797510056000000000");
        fs::create_dir_all(&old_rules).unwrap();
        fs::create_dir_all(&newer_manual).unwrap();
        fs::create_dir_all(&oldest_host).unwrap();

        fs::write(
            old_rules.join("SurgePilot.dconf"),
            "[Rule]\nDOMAIN-SUFFIX,github.com,Proxy\nDOMAIN,claude.ai,AI\n",
        )
        .unwrap();
        fs::write(
            oldest_host.join("SurgePilot-Host.dconf"),
            "[Host]\n*.example.com = 223.5.5.5\n",
        )
        .unwrap();

        let list = list_backups_in_dirs(&[(root.to_path_buf(), true)]);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].name, "Profiles_snapshot_1797610745");
        assert_eq!(list[0].kind, BackupKind::Manual);
        assert_eq!(list[1].name, "Rules_1797595680000000000");
        assert_eq!(list[1].kind, BackupKind::RulesAuto);
        assert_eq!(list[1].rule_count, Some(2));
        assert_eq!(list[2].name, "Host_1797510056000000000");
        assert_eq!(list[2].kind, BackupKind::HostAuto);
        assert_eq!(list[2].host_count, Some(1));
    }

    #[test]
    fn diffs_snapshot_against_live_and_masks_secrets() {
        let tmp = tempfile::tempdir().unwrap();
        let live = tmp.path().join("Profiles");
        let backups = tmp.path().join("backups");
        let snap = backups.join("Rules_1797595680000000000");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&snap).unwrap();

        fs::write(
            live.join("SurgePilot.dconf"),
            "[Rule]\nDOMAIN-SUFFIX,github.com,Proxy\nDOMAIN-SUFFIX,new.com,AI\n",
        )
        .unwrap();
        fs::write(
            snap.join("SurgePilot.dconf"),
            "[Rule]\nDOMAIN-SUFFIX,github.com,Proxy\nDOMAIN-SUFFIX,old.com,DIRECT\n",
        )
        .unwrap();
        fs::write(
            live.join("AI.conf"),
            "[Proxy]\n#!include https://sub.secret.example/token=xyz\n",
        )
        .unwrap();
        fs::write(
            snap.join("AI.conf"),
            "[Proxy]\n#!include https://sub.secret.example/token=abc\n",
        )
        .unwrap();

        let entry = inspect_backup_dir(&snap, true);
        let diff = diff_backup_against_dir(&entry, &live, "AI", true);
        assert_eq!(diff.changed_files, 1); // AI.conf masked both to same origin/…
        assert_eq!(diff.total_added, 1);
        assert_eq!(diff.total_removed, 1);
        let dconf = diff
            .files
            .iter()
            .find(|f| f.file_name == "SurgePilot.dconf")
            .unwrap();
        assert_eq!(dconf.status, DiffFileStatus::Modified);
        assert!(
            dconf
                .lines
                .iter()
                .any(|l| l.kind == DiffLineKind::Added && l.text.contains("old.com"))
        );
        assert!(
            dconf
                .lines
                .iter()
                .any(|l| l.kind == DiffLineKind::Removed && l.text.contains("new.com"))
        );
    }

    #[test]
    fn restore_creates_safety_backup_and_restores_files() {
        let tmp = tempfile::tempdir().unwrap();
        let live = tmp.path().join("Profiles");
        let backups = tmp.path().join("backups");
        let snap = backups.join("Rules_1797595680000000000");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&snap).unwrap();

        fs::write(
            live.join("SurgePilot.dconf"),
            "[Rule]\nDOMAIN,live.com,AI\n",
        )
        .unwrap();
        fs::write(
            snap.join("SurgePilot.dconf"),
            "[Rule]\nDOMAIN,restored.com,DIRECT\n",
        )
        .unwrap();

        let entry = inspect_backup_dir(&snap, true);
        let summary = restore_backup_into_dir(&entry, &live, &backups, "AI", false).unwrap();
        assert_eq!(summary.restored_files, vec!["SurgePilot.dconf"]);
        assert!(summary.safety_backup_name.starts_with("PreRestore_"));
        assert_eq!(
            fs::read_to_string(live.join("SurgePilot.dconf")).unwrap(),
            "[Rule]\nDOMAIN,restored.com,DIRECT\n"
        );
        // Safety snapshot holds previous live content!
        assert_eq!(
            fs::read_to_string(
                backups
                    .join(&summary.safety_backup_name)
                    .join("SurgePilot.dconf")
            )
            .unwrap(),
            "[Rule]\nDOMAIN,live.com,AI\n"
        );
    }

    #[test]
    fn prune_keeps_manual_and_latest_auto_backups() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("Profiles_snapshot_1797500000")).unwrap();
        fs::create_dir_all(root.join("BeforeQUIC_20261217")).unwrap();
        for i in 1..=5u64 {
            fs::create_dir_all(root.join(format!("Rules_{}000000000", 1797590000 + i))).unwrap();
        }

        let removed = prune_old_auto_backups_in_root(root, 2).unwrap();
        assert_eq!(removed, 3);
        let remaining = list_backups_in_dirs(&[(root.to_path_buf(), true)]);
        assert_eq!(remaining.len(), 4); // 2 manual/named + 2 newest auto
        assert!(remaining.iter().any(|b| b.kind == BackupKind::Manual));
        assert!(remaining.iter().any(|b| b.kind == BackupKind::Named));
    }

    #[test]
    fn delete_rejects_path_outside_managed_root() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("backups");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();

        let forged = inspect_backup_dir(&outside, true);
        assert!(delete_backup_in_root(&forged, &root).is_err());
        assert!(outside.is_dir());
    }
}
