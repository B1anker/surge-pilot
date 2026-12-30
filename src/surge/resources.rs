use super::{
    PolicyGroup, SURGE_CLI_PATH, extract_host, has_surge_cli, mask_sensitive_url,
    safe_ruleset_display_name, split_surge_csv,
};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const STALE_THRESHOLD_SECS: u64 = 3 * 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceCategory {
    ProxySource,
    RuleSet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceSourceKind {
    Include,
    PolicyPath,
    LocalList,
    RemoteRuleset,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResourceSyncState {
    Ready,
    Active,
    Updating,
    Stale { days: u64 },
    Failed { message: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyNodePreview {
    pub name: String,
    pub protocol: String,
    pub active_in_groups: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceContentPreview {
    pub total_lines: usize,
    pub effective_entries: usize,
    pub file_size_bytes: u64,
    pub type_breakdown: Vec<(String, usize)>,
    pub preview_lines: Vec<String>,
    pub sample_domain: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ExternalResource {
    pub id: String,
    pub cli_key: Option<String>,
    pub category: ResourceCategory,
    pub source_kind: ResourceSourceKind,
    pub type_badge: String,
    pub kind_subtitle: String,
    pub is_local: bool,
    pub title: String,
    pub raw_source: String,
    pub url_masked: String,
    pub local_file_path: Option<PathBuf>,
    pub sync_state: ResourceSyncState,
    pub updated_at_ts: Option<u64>,
    pub updated_at_full: String,
    pub bound_policies: Vec<String>,
    pub rule_flags: String,
    pub rule_order: Option<usize>,
    pub item_count: Option<usize>,
    pub file_size_bytes: Option<u64>,
    pub hit_count: usize,
    pub nodes: Vec<ProxyNodePreview>,
    pub from_module: Option<String>,
}

impl ExternalResource {
    pub fn is_proxy_source(&self) -> bool {
        self.category == ResourceCategory::ProxySource
    }

    pub fn display_source(&self, privacy_mode: bool) -> String {
        if !privacy_mode || self.is_local {
            return self.raw_source.clone();
        }
        self.url_masked.clone()
    }

    pub fn source_host_tag(&self) -> String {
        if self.is_local {
            return "本地文件".to_string();
        }
        let host = extract_host(&self.raw_source);
        if host.is_empty() {
            return "远程资源".to_string();
        }
        if host.contains("jsdelivr") {
            "jsDelivr".to_string()
        } else if host.contains("github") {
            "GitHub".to_string()
        } else {
            host
        }
    }

    pub fn relative_updated_label(&self, now_ts: u64) -> String {
        format_relative_time(self.updated_at_ts, now_ts, self.is_local)
    }
}

#[derive(serde::Deserialize)]
struct RawExternalList {
    #[serde(default)]
    defines: Vec<RawExternalDefine>,
}

#[derive(Clone, serde::Deserialize)]
struct RawExternalDefine {
    #[serde(default)]
    key: String,
    #[serde(default)]
    path: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    local: bool,
    #[serde(default)]
    ready: bool,
    #[serde(default)]
    updating: bool,
    #[serde(rename = "updatedAt", default)]
    updated_at: Option<f64>,
    #[serde(rename = "fromModule", default)]
    from_module: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct ProfileBindings {
    /// `[Proxy]` `#!include <url_or_path>` entries in order
    proxy_includes: Vec<String>,
    /// Policy groups with `include-all-proxies=true`
    include_all_groups: Vec<String>,
    /// `policy-path=<src>` or `external-policy-url=<src>` -> consuming policy group names
    policy_path_groups: HashMap<String, Vec<String>>,
    /// `RULE-SET,<src>,<policy>[,flags]` -> (policies, flags, first 1-based rule order)
    ruleset_bindings: HashMap<String, RulesetBinding>,
}

#[derive(Clone, Debug, Default)]
struct RulesetBinding {
    policies: Vec<String>,
    flags: String,
    order: usize,
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn format_relative_time(updated_at_ts: Option<u64>, now_ts: u64, is_local: bool) -> String {
    let Some(ts) = updated_at_ts else {
        return if is_local {
            "local".to_string()
        } else {
            "—".to_string()
        };
    };
    let diff = now_ts.saturating_sub(ts);
    if diff < 60 {
        "刚刚".to_string()
    } else if diff < 3600 {
        format!("{}m 前", diff / 60)
    } else if diff < 86_400 {
        format!("{}h 前", diff / 3600)
    } else {
        format!("{}天前", diff / 86_400)
    }
}

pub fn format_compact_count(count: usize) -> String {
    if count >= 10_000 {
        format!("{:.1}k", count as f64 / 1000.0)
    } else {
        count.to_string()
    }
}

fn local_tz_offset_secs() -> i64 {
    crate::platform::local_tz_offset_secs()
}

/// Formats a Unix epoch timestamp into `YYYY-MM-DD HH:MM:SS` in local timezone without external crates.
pub fn format_unix_local(ts: u64) -> String {
    format_unix_with_offset(ts, local_tz_offset_secs())
}

fn format_unix_with_offset(ts: u64, offset_secs: i64) -> String {
    let adjusted = ts as i64 + offset_secs;
    let days = adjusted.div_euclid(86_400);
    let secs_of_day = adjusted.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

/// Privacy-safe display URL:
/// - Sensitive subscriptions (airport `#!include`, `policy-path`, or URLs with auth/query) hide the entire path.
/// - Public `.list` rulesets keep host + filename while masking middle segments.
pub fn format_masked_source_url(raw: &str, sensitive_subscription: bool) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "本地资源".to_string();
    }
    if !trimmed.contains("://") {
        return trimmed.to_string();
    }
    let Ok(u) = url::Url::parse(trimmed) else {
        return mask_sensitive_url(trimmed);
    };
    let origin = u.origin().ascii_serialization();
    if sensitive_subscription
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
    {
        return format!("{origin}/••••••");
    }
    if let Some(tail) = safe_ruleset_display_name(trimmed) {
        format!("{origin}/…/{tail}")
    } else {
        format!("{origin}/…")
    }
}

/// Pure-Rust RFC 1321 MD5 (lowercase hex) to map Surge's cached resource filenames without extra crates.
pub fn md5_hex(input: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            m[i] = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = String::with_capacity(32);
    for word in [a0, b0, c0, d0] {
        for byte in word.to_le_bytes() {
            use std::fmt::Write;
            let _ = write!(&mut out, "{byte:02x}");
        }
    }
    out
}

fn surge_profiles_dir() -> PathBuf {
    crate::platform::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Library/Application Support/Surge/Profiles")
}

fn surge_external_cache_dir() -> PathBuf {
    crate::platform::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Library/Caches/com.nssurge.surge-mac/External Resource")
}

fn parse_profile_bindings(active_profile_name: &str, profiles_dir: &Path) -> ProfileBindings {
    let mut bindings = ProfileBindings::default();
    let conf_path = profiles_dir.join(format!("{active_profile_name}.conf"));
    let Ok(conf_text) = fs::read_to_string(&conf_path) else {
        return bindings;
    };

    let mut rule_sources: Vec<String> = Vec::new();
    let mut section = String::new();
    for raw in conf_text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line.to_ascii_lowercase();
            continue;
        }
        if section == "[proxy]" {
            if let Some(rest) = line.strip_prefix("#!include") {
                let target = rest.trim().split_whitespace().next().unwrap_or("");
                if !target.is_empty() && !bindings.proxy_includes.iter().any(|x| x == target) {
                    bindings.proxy_includes.push(target.to_string());
                }
            }
            continue;
        }
        if section == "[proxy group]" {
            if line.starts_with('#') {
                continue;
            }
            let clean = line.split('#').next().unwrap_or(line).trim();
            let Some((group_name, rhs)) = clean.split_once('=') else {
                continue;
            };
            let group_name = group_name.trim().to_string();
            if group_name.is_empty() {
                continue;
            }
            let parts = split_surge_csv(rhs);
            for part in parts {
                let p = part.trim();
                let lower = p.to_ascii_lowercase();
                if lower == "include-all-proxies=true" || lower == "include-all-proxies=1" {
                    if !bindings.include_all_groups.contains(&group_name) {
                        bindings.include_all_groups.push(group_name.clone());
                    }
                } else if let Some(val) =
                    strip_kv_ci(p, "policy-path").or_else(|| strip_kv_ci(p, "external-policy-url"))
                {
                    let key = val.trim_matches('"').to_string();
                    if !key.is_empty() {
                        let list = bindings.policy_path_groups.entry(key).or_default();
                        if !list.contains(&group_name) {
                            list.push(group_name.clone());
                        }
                    }
                }
            }
            continue;
        }
        if section == "[rule]" {
            if let Some(rest) = line.strip_prefix("#!include") {
                let target = rest.trim().trim_matches('"');
                if !target.is_empty() && !target.contains("://") {
                    if let Ok(extra) = fs::read_to_string(profiles_dir.join(target)) {
                        rule_sources.push(extra);
                    }
                }
            } else {
                rule_sources.push(line.to_string());
            }
        }
    }

    // Also inspect local overlay module if present
    let module_path = profiles_dir.join("SurgePilot.sgmodule");
    if let Ok(mod_text) = fs::read_to_string(&module_path) {
        rule_sources.insert(0, mod_text);
    }

    let mut rule_order = 0usize;
    for block in rule_sources {
        let mut in_rule_section = !block.contains('[');
        for raw in block.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_rule_section = line.eq_ignore_ascii_case("[Rule]");
                continue;
            }
            if !in_rule_section || line.starts_with('#') {
                continue;
            }
            rule_order += 1;
            let rule_part = line.split('#').next().unwrap_or(line).trim();
            let parts = split_surge_csv(rule_part);
            if parts.len() >= 3 && parts[0].eq_ignore_ascii_case("RULE-SET") {
                let src = parts[1].trim_matches('"').to_string();
                let policy = parts[2].trim().to_string();
                let flags = if parts.len() > 3 {
                    parts[3..].join(",")
                } else {
                    String::new()
                };
                if !src.is_empty() && !policy.is_empty() {
                    let entry =
                        bindings
                            .ruleset_bindings
                            .entry(src)
                            .or_insert_with(|| RulesetBinding {
                                policies: Vec::new(),
                                flags: flags.clone(),
                                order: rule_order,
                            });
                    if !entry.policies.contains(&policy) {
                        entry.policies.push(policy);
                    }
                    if entry.flags.is_empty() && !flags.is_empty() {
                        entry.flags = flags;
                    }
                }
            }
        }
    }

    bindings
}

fn strip_kv_ci<'a>(input: &'a str, key: &str) -> Option<&'a str> {
    let (k, v) = input.split_once('=')?;
    k.trim().eq_ignore_ascii_case(key).then(|| v.trim())
}

fn fetch_ruleset_hit_counts() -> HashMap<String, usize> {
    if !has_surge_cli() {
        return HashMap::new();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["dump", "rule-usage"])
        .output()
    else {
        return HashMap::new();
    };
    if !output.status.success() {
        return HashMap::new();
    }
    parse_ruleset_hit_counts(&String::from_utf8_lossy(&output.stdout))
}

pub(crate) fn parse_ruleset_hit_counts(stdout: &str) -> HashMap<String, usize> {
    let mut hits = HashMap::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        let Some((count_str, rule_str)) = trimmed.split_once(|c: char| c.is_whitespace()) else {
            continue;
        };
        let Ok(count) = count_str.trim().parse::<usize>() else {
            continue;
        };
        let rule_str = rule_str.trim();
        let Some(rest) = rule_str.strip_prefix("RULE-SET,") else {
            continue;
        };
        let src = rest
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"');
        if !src.is_empty() {
            *hits.entry(src.to_string()).or_insert(0) += count;
        }
    }
    hits
}

fn file_mtime_and_size(path: &Path) -> (Option<u64>, Option<u64>) {
    let Ok(meta) = fs::metadata(path) else {
        return (None, None);
    };
    let size = Some(meta.len());
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    (mtime, size)
}

fn normalize_protocol(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "ss" | "shadowsocks" => "SS".to_string(),
        "trojan" => "Trojan".to_string(),
        "vmess" => "VMess".to_string(),
        "vless" => "VLESS".to_string(),
        "snell" => "Snell".to_string(),
        "hysteria2" | "hy2" => "Hysteria2".to_string(),
        "tuic" => "TUIC".to_string(),
        "socks5" | "socks5-tls" => "SOCKS5".to_string(),
        "http" | "https" => "HTTP".to_string(),
        "wireguard" => "WireGuard".to_string(),
        "external" => "External".to_string(),
        other if !other.is_empty() => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => "Proxy".to_string(),
            }
        }
        _ => "Proxy".to_string(),
    }
}

fn parse_proxy_nodes_from_file(
    path: &Path,
    is_full_conf: bool,
    groups: &[PolicyGroup],
) -> Vec<ProxyNodePreview> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let reader = BufReader::new(file);
    let mut in_proxy_section = !is_full_conf;
    let mut nodes = Vec::new();

    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_proxy_section = trimmed.eq_ignore_ascii_case("[Proxy]");
            continue;
        }
        if !in_proxy_section {
            continue;
        }
        let Some((name, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        let name = name.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let proto_raw = rhs.split(',').next().unwrap_or("").trim();
        let protocol = normalize_protocol(proto_raw);
        let active_in_groups = groups
            .iter()
            .filter(|g| g.selected_node == name)
            .map(|g| g.id.clone())
            .collect();
        nodes.push(ProxyNodePreview {
            name,
            protocol,
            active_in_groups,
        });
    }
    nodes
}

fn count_ruleset_entries(path: &Path) -> Option<usize> {
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);
    let mut count = 0usize;
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("//")
            || trimmed.starts_with(';')
        {
            continue;
        }
        count += 1;
    }
    Some(count)
}

fn resolve_resource_file(
    raw_source: &str,
    is_local: bool,
    is_include: bool,
    profiles_dir: &Path,
    cache_dir: &Path,
) -> Option<PathBuf> {
    if is_local {
        let candidate = Path::new(raw_source);
        let path = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            profiles_dir.join(raw_source)
        };
        return path.is_file().then_some(path);
    }
    if !raw_source.contains("://") {
        let path = profiles_dir.join(raw_source);
        return path.is_file().then_some(path);
    }
    let hash = md5_hex(raw_source.as_bytes());
    if is_include {
        let managed = profiles_dir.join(".managed").join(format!("{hash}.conf"));
        if managed.is_file() {
            return Some(managed);
        }
    }
    let cached = cache_dir.join(&hash);
    cached.is_file().then_some(cached)
}

fn compute_sync_state(
    is_local: bool,
    is_include: bool,
    ready: bool,
    updating: bool,
    error: Option<String>,
    updated_at_ts: Option<u64>,
    now_ts: u64,
) -> ResourceSyncState {
    if updating {
        return ResourceSyncState::Updating;
    }
    if let Some(msg) = error.filter(|s| !s.trim().is_empty()) {
        return ResourceSyncState::Failed { message: msg };
    }
    if !ready {
        return ResourceSyncState::Failed {
            message: "资源未就绪或上次拉取失败".to_string(),
        };
    }
    if !is_local {
        if let Some(ts) = updated_at_ts {
            let age = now_ts.saturating_sub(ts);
            if age >= STALE_THRESHOLD_SECS {
                return ResourceSyncState::Stale {
                    days: (age / 86_400).max(1),
                };
            }
        }
    }
    if is_include {
        ResourceSyncState::Active
    } else {
        ResourceSyncState::Ready
    }
}

pub fn fetch_external_resources_with_groups(
    active_profile_name: &str,
    groups: &[PolicyGroup],
) -> Vec<ExternalResource> {
    if super::mihomo::is_mihomo_backend() {
        return super::mihomo::fetch_external_resources_with_groups(active_profile_name, groups);
    }
    let profiles_dir = surge_profiles_dir();
    let cache_dir = surge_external_cache_dir();
    let now_ts = now_unix_secs();

    let raw_json = read_external_list();

    let hits = fetch_ruleset_hit_counts();

    build_external_resources(
        active_profile_name,
        groups,
        &profiles_dir,
        &cache_dir,
        raw_json.as_deref(),
        &hits,
        now_ts,
    )
}

pub(crate) fn build_external_resources(
    active_profile_name: &str,
    groups: &[PolicyGroup],
    profiles_dir: &Path,
    cache_dir: &Path,
    raw_cli_json: Option<&str>,
    hit_counts: &HashMap<String, usize>,
    now_ts: u64,
) -> Vec<ExternalResource> {
    let bindings = parse_profile_bindings(active_profile_name, profiles_dir);
    let mut items = Vec::new();
    let mut seen_sources = HashSet::new();

    // 1. `[Proxy]` `#!include` subscriptions from active profile
    for raw_url in &bindings.proxy_includes {
        let is_local = !raw_url.contains("://");
        let host = extract_host(raw_url);
        let title = if is_local {
            safe_ruleset_display_name(raw_url).unwrap_or_else(|| raw_url.clone())
        } else if !host.is_empty() {
            host
        } else {
            "机场节点订阅".to_string()
        };
        let local_file = resolve_resource_file(raw_url, is_local, true, profiles_dir, cache_dir);
        let (mtime, size) = local_file
            .as_deref()
            .map(file_mtime_and_size)
            .unwrap_or((None, None));
        let nodes = local_file
            .as_deref()
            .map(|p| parse_proxy_nodes_from_file(p, true, groups))
            .unwrap_or_default();
        let item_count = if !nodes.is_empty() {
            Some(nodes.len())
        } else {
            None
        };
        let updated_at_full = mtime
            .map(format_unix_local)
            .unwrap_or_else(|| "托管自动同步".to_string());
        let sync_state = compute_sync_state(is_local, true, true, false, None, mtime, now_ts);
        let id = format!("include:{}", md5_hex(raw_url.as_bytes()));
        seen_sources.insert(raw_url.clone());

        items.push(ExternalResource {
            id,
            cli_key: None,
            category: ResourceCategory::ProxySource,
            source_kind: ResourceSourceKind::Include,
            type_badge: "#!include".to_string(),
            kind_subtitle: "托管机场订阅 · #!include".to_string(),
            is_local,
            title,
            raw_source: raw_url.clone(),
            url_masked: format_masked_source_url(raw_url, true),
            local_file_path: local_file,
            sync_state,
            updated_at_ts: mtime,
            updated_at_full,
            bound_policies: bindings.include_all_groups.clone(),
            rule_flags: String::new(),
            rule_order: None,
            item_count,
            file_size_bytes: size,
            hit_count: 0,
            nodes,
            from_module: None,
        });
    }

    // 2. Live external resources from `surge-cli external-resource list --raw`
    if let Some(json_str) = raw_cli_json {
        if let Ok(parsed) = serde_json::from_str::<RawExternalList>(json_str) {
            for def in parsed.defines {
                if def.path.trim().is_empty() {
                    continue;
                }
                let is_proxy = def.kind == "policy-group";
                let category = if is_proxy {
                    ResourceCategory::ProxySource
                } else {
                    ResourceCategory::RuleSet
                };
                let source_kind = match (is_proxy, def.local) {
                    (true, true) => ResourceSourceKind::LocalList,
                    (true, false) => ResourceSourceKind::PolicyPath,
                    (false, true) => ResourceSourceKind::LocalList,
                    (false, false) => ResourceSourceKind::RemoteRuleset,
                };
                let type_badge = match source_kind {
                    ResourceSourceKind::Include => "#!include",
                    ResourceSourceKind::PolicyPath => "policy-path",
                    ResourceSourceKind::LocalList => "本地列表",
                    ResourceSourceKind::RemoteRuleset => "远程 .list",
                }
                .to_string();
                let kind_subtitle = match source_kind {
                    ResourceSourceKind::Include => "托管机场订阅 · #!include",
                    ResourceSourceKind::PolicyPath => "Policy-Path 机场订阅",
                    ResourceSourceKind::LocalList if is_proxy => "本地节点列表 · policy-path",
                    ResourceSourceKind::LocalList => "本地规则集 · RULE-SET",
                    ResourceSourceKind::RemoteRuleset => "外部规则集 · RULE-SET",
                }
                .to_string();

                let title = safe_ruleset_display_name(&def.path).unwrap_or_else(|| {
                    let host = extract_host(&def.path);
                    if !host.is_empty() {
                        host
                    } else {
                        format_masked_source_url(&def.path, is_proxy)
                    }
                });

                let local_file =
                    resolve_resource_file(&def.path, def.local, false, profiles_dir, cache_dir);
                let (file_mtime, file_size) = local_file
                    .as_deref()
                    .map(file_mtime_and_size)
                    .unwrap_or((None, None));
                let updated_at_ts = def
                    .updated_at
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .map(|v| v as u64)
                    .or(file_mtime);
                let updated_at_full = updated_at_ts.map(format_unix_local).unwrap_or_else(|| {
                    if def.local {
                        "本地文件".to_string()
                    } else {
                        "未知".to_string()
                    }
                });

                let sync_state = compute_sync_state(
                    def.local,
                    false,
                    def.ready,
                    def.updating,
                    def.error,
                    updated_at_ts,
                    now_ts,
                );

                let (bound_policies, rule_flags, rule_order) = if is_proxy {
                    let mut policies = bindings
                        .policy_path_groups
                        .get(&def.path)
                        .cloned()
                        .unwrap_or_default();
                    if policies.is_empty() {
                        if let Some(fname) =
                            Path::new(&def.path).file_name().and_then(|s| s.to_str())
                        {
                            policies = bindings
                                .policy_path_groups
                                .get(fname)
                                .cloned()
                                .unwrap_or_default();
                        }
                    }
                    (policies, String::new(), None)
                } else {
                    let matched = bindings.ruleset_bindings.get(&def.path).or_else(|| {
                        let fname = Path::new(&def.path).file_name()?.to_str()?;
                        bindings.ruleset_bindings.get(fname)
                    });
                    match matched {
                        Some(b) => (b.policies.clone(), b.flags.clone(), Some(b.order)),
                        None => (Vec::new(), String::new(), None),
                    }
                };

                let (nodes, item_count) = if is_proxy {
                    let parsed_nodes = local_file
                        .as_deref()
                        .map(|p| parse_proxy_nodes_from_file(p, false, groups))
                        .unwrap_or_default();
                    let cnt = if !parsed_nodes.is_empty() {
                        Some(parsed_nodes.len())
                    } else if let Some(first_group) = bound_policies.first() {
                        groups
                            .iter()
                            .find(|g| g.id == *first_group)
                            .map(|g| g.options.len())
                            .filter(|n| *n > 0)
                    } else {
                        None
                    };
                    (parsed_nodes, cnt)
                } else {
                    let cnt = local_file.as_deref().and_then(count_ruleset_entries);
                    (Vec::new(), cnt)
                };

                let hit_count = hit_counts.get(&def.path).copied().unwrap_or(0);
                let id = if def.key.is_empty() {
                    format!("res:{}", md5_hex(def.path.as_bytes()))
                } else {
                    def.key.clone()
                };
                seen_sources.insert(def.path.clone());

                items.push(ExternalResource {
                    id,
                    cli_key: (!def.key.is_empty()).then_some(def.key),
                    category,
                    source_kind,
                    type_badge,
                    kind_subtitle,
                    is_local: def.local,
                    title,
                    raw_source: def.path.clone(),
                    url_masked: format_masked_source_url(&def.path, is_proxy),
                    local_file_path: local_file,
                    sync_state,
                    updated_at_ts,
                    updated_at_full,
                    bound_policies,
                    rule_flags,
                    rule_order,
                    item_count,
                    file_size_bytes: file_size,
                    hit_count,
                    nodes,
                    from_module: def.from_module,
                });
            }
        }
    }

    // Fallback when Surge CLI is offline: surface RULE-SET / policy-path references parsed from profile files
    if raw_cli_json.is_none() {
        for (src, group_list) in &bindings.policy_path_groups {
            if seen_sources.contains(src) {
                continue;
            }
            let is_local = !src.contains("://");
            let local_file = resolve_resource_file(src, is_local, false, profiles_dir, cache_dir);
            let (mtime, size) = local_file
                .as_deref()
                .map(file_mtime_and_size)
                .unwrap_or((None, None));
            let nodes = local_file
                .as_deref()
                .map(|p| parse_proxy_nodes_from_file(p, false, groups))
                .unwrap_or_default();
            let title = safe_ruleset_display_name(src).unwrap_or_else(|| src.clone());
            items.push(ExternalResource {
                id: format!("offline-pg:{}", md5_hex(src.as_bytes())),
                cli_key: None,
                category: ResourceCategory::ProxySource,
                source_kind: if is_local {
                    ResourceSourceKind::LocalList
                } else {
                    ResourceSourceKind::PolicyPath
                },
                type_badge: if is_local {
                    "本地列表"
                } else {
                    "policy-path"
                }
                .to_string(),
                kind_subtitle: if is_local {
                    "本地节点列表 · policy-path"
                } else {
                    "Policy-Path 机场订阅"
                }
                .to_string(),
                is_local,
                title,
                raw_source: src.clone(),
                url_masked: format_masked_source_url(src, true),
                local_file_path: local_file,
                sync_state: ResourceSyncState::Ready,
                updated_at_ts: mtime,
                updated_at_full: mtime
                    .map(format_unix_local)
                    .unwrap_or_else(|| "离线模式".to_string()),
                bound_policies: group_list.clone(),
                rule_flags: String::new(),
                rule_order: None,
                item_count: (!nodes.is_empty()).then_some(nodes.len()),
                file_size_bytes: size,
                hit_count: 0,
                nodes,
                from_module: None,
            });
        }

        let mut ruleset_entries: Vec<(&String, &RulesetBinding)> =
            bindings.ruleset_bindings.iter().collect();
        ruleset_entries.sort_by_key(|(_, b)| b.order);
        for (src, b) in ruleset_entries {
            if seen_sources.contains(src)
                || src.eq_ignore_ascii_case("LAN")
                || src.eq_ignore_ascii_case("SYSTEM")
            {
                continue;
            }
            let is_local = !src.contains("://");
            let local_file = resolve_resource_file(src, is_local, false, profiles_dir, cache_dir);
            let (mtime, size) = local_file
                .as_deref()
                .map(file_mtime_and_size)
                .unwrap_or((None, None));
            let count = local_file.as_deref().and_then(count_ruleset_entries);
            let title = safe_ruleset_display_name(src).unwrap_or_else(|| src.clone());
            items.push(ExternalResource {
                id: format!("offline-rs:{}", md5_hex(src.as_bytes())),
                cli_key: None,
                category: ResourceCategory::RuleSet,
                source_kind: if is_local {
                    ResourceSourceKind::LocalList
                } else {
                    ResourceSourceKind::RemoteRuleset
                },
                type_badge: if is_local {
                    "本地列表"
                } else {
                    "远程 .list"
                }
                .to_string(),
                kind_subtitle: "外部规则集 · RULE-SET".to_string(),
                is_local,
                title,
                raw_source: src.clone(),
                url_masked: format_masked_source_url(src, false),
                local_file_path: local_file,
                sync_state: ResourceSyncState::Ready,
                updated_at_ts: mtime,
                updated_at_full: mtime
                    .map(format_unix_local)
                    .unwrap_or_else(|| "离线模式".to_string()),
                bound_policies: b.policies.clone(),
                rule_flags: b.flags.clone(),
                rule_order: Some(b.order),
                item_count: count,
                file_size_bytes: size,
                hit_count: hit_counts.get(src).copied().unwrap_or(0),
                nodes: Vec::new(),
                from_module: None,
            });
        }
    }

    // Sort proxy sources first, then rulesets preserving Surge rule order where known
    items.sort_by(|a, b| {
        let cat_a = if a.is_proxy_source() { 0u8 } else { 1u8 };
        let cat_b = if b.is_proxy_source() { 0u8 } else { 1u8 };
        cat_a.cmp(&cat_b).then_with(|| {
            a.rule_order
                .unwrap_or(usize::MAX)
                .cmp(&b.rule_order.unwrap_or(usize::MAX))
        })
    });

    items
}

fn read_external_list() -> Option<String> {
    let output = Command::new(SURGE_CLI_PATH)
        .args(["external-resource", "list", "--raw"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

pub struct ResourceUpdate {
    pub list: Vec<ExternalResource>,
    pub issues: HashMap<String, String>,
    pub message: String,
}

#[derive(Default)]
struct UpdateCheck {
    issues: HashMap<String, String>,
    failed: usize,
}

impl UpdateCheck {
    fn pending(&self) -> usize {
        self.issues.len() - self.failed
    }

    fn summary(&self, total: usize) -> String {
        match (self.failed, self.pending()) {
            (0, 0) => format!("已更新 {total} 项外部资源"),
            (0, n) => format!("{n} 项未确认更新，请查看标记的资源"),
            (n, 0) => format!("{n} 项更新失败，请查看标记的资源"),
            (n, m) => format!("{n} 项更新失败，{m} 项未确认"),
        }
    }
}

fn check_updates(
    targets: &[RawExternalDefine],
    latest: &[RawExternalDefine],
) -> Result<UpdateCheck, String> {
    let mut check = UpdateCheck::default();
    for old in targets {
        let new = latest
            .iter()
            .find(|d| d.key == old.key && d.path == old.path)
            .ok_or("更新后资源列表已变化，无法确认更新结果")?;
        let reason = if new.updating {
            "Surge 仍在更新，请稍后查看".into()
        } else if let Some(error) = new.error.as_ref().filter(|s| !s.trim().is_empty()) {
            check.failed += 1;
            format!("更新失败：{}", error.replace(&new.path, "该资源"))
        } else if !new.ready {
            check.failed += 1;
            "更新失败：资源未就绪".into()
        } else if !new.local
            && new.updated_at.unwrap_or_default() <= old.updated_at.unwrap_or_default()
        {
            // A usable cached copy can stay ready after a failed download.
            "更新时间未变化，无法确认本次更新".into()
        } else {
            continue;
        };
        check.issues.insert(old.key.clone(), reason);
    }
    Ok(check)
}

const SURGE_INCLUDE_UA: &str = "Surge/3200 CFNetwork/1498.700.2 Darwin/23.6.0";
const MAX_REMOTE_INCLUDE_BYTES: usize = 32 * 1024 * 1024;

fn validate_remote_include_body(bytes: &[u8]) -> Result<&str, String> {
    if bytes.is_empty() {
        return Err("订阅服务器返回空内容（0 字节），链接可能已失效或过期，请点击「替换链接」".into());
    }
    if bytes.len() > MAX_REMOTE_INCLUDE_BYTES {
        return Err("订阅文件体积异常，已拒绝覆盖".into());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "订阅返回非 UTF-8 文本，链接可能已失效".to_string())?;
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("订阅服务器返回空内容，链接可能已失效或过期，请点击「替换链接」".into());
    }
    let head = trimmed
        .chars()
        .take(512)
        .collect::<String>()
        .to_ascii_lowercase();
    if head.starts_with("<!doctype html") || head.starts_with("<html") || head.contains("<html") {
        return Err(
            "订阅返回的是网页（HTML）而非 Surge 配置，可能触发验证或链接已失效，请检查或「替换链接」"
                .into(),
        );
    }
    let has_surge_section = trimmed.lines().any(|l| {
        let s = l.trim();
        s.eq_ignore_ascii_case("[Proxy]")
            || s.eq_ignore_ascii_case("[Proxy Group]")
            || s.eq_ignore_ascii_case("[Rule]")
            || s.eq_ignore_ascii_case("[General]")
            || s.eq_ignore_ascii_case("[Host]")
    });
    if !has_surge_section {
        return Err(
            "订阅内容缺少有效的 Surge 配置段（如 [Proxy]），已保护原缓存不被覆盖，请检查或「替换链接」"
                .into(),
        );
    }
    Ok(text)
}

fn fetch_remote_include_bytes(url: &str) -> Result<Vec<u8>, String> {
    let parsed = url::Url::parse(url).map_err(|_| "订阅链接格式无效".to_string())?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return Err("仅支持 http/https 远程订阅链接".into());
    }
    let out = crate::platform::quiet_command(crate::platform::curl_bin())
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
            SURGE_INCLUDE_UA,
            "-w",
            "\n%{http_code}",
            url,
        ])
        .output()
        .map_err(|e| format!("调用 curl 下载订阅失败: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "下载订阅失败，请检查网络连接".into()
        } else {
            let masked = err.replace(url, &format_masked_source_url(url, true));
            format!("下载订阅失败：{masked}")
        });
    }
    let Some(nl) = out.stdout.iter().rposition(|&b| b == b'\n') else {
        return Err("无法解析订阅服务器响应".into());
    };
    let status: u16 = String::from_utf8_lossy(&out.stdout[nl + 1..])
        .trim()
        .parse()
        .unwrap_or(0);
    if !(200..300).contains(&status) {
        return Err(format!(
            "订阅服务器返回 HTTP {status}，链接可能已过期或被拦截，请检查或点击「替换链接」"
        ));
    }
    Ok(out.stdout[..nl].to_vec())
}

fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("缓存路径无效")?;
    fs::create_dir_all(parent).map_err(|e| format!("创建缓存目录失败: {e}"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("创建临时缓存文件失败: {e}"))?;
    std::io::Write::write_all(&mut tmp, bytes).map_err(|e| format!("写入订阅缓存失败: {e}"))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| format!("落盘订阅缓存失败: {e}"))?;
    tmp.persist(path)
        .map_err(|e| format!("替换订阅缓存失败: {}", e.error))?;
    Ok(())
}

/// Validates and writes new `#!include` cache bytes with automatic rollback if
/// `check_and_reload` fails. Returns `Ok(true)` when content changed and reloaded,
/// or `Ok(false)` when remote content matched the existing cache byte-for-byte.
fn apply_remote_include_bytes_with(
    cache_path: &Path,
    new_bytes: &[u8],
    check_and_reload: impl FnOnce() -> Result<(), String>,
) -> Result<bool, String> {
    validate_remote_include_body(new_bytes)?;
    let previous = fs::read(cache_path).ok();
    if previous.as_deref() == Some(new_bytes) {
        // Content unchanged; touch mtime by rewriting atomically only if needed or updating metadata.
        let _ = fs::OpenOptions::new()
            .write(true)
            .open(cache_path)
            .and_then(|f| f.set_modified(SystemTime::now()));
        return Ok(false);
    }
    atomic_write_bytes(cache_path, new_bytes)?;
    if let Err(err) = check_and_reload() {
        match previous {
            Some(old) => {
                let _ = atomic_write_bytes(cache_path, &old);
            }
            None => {
                let _ = fs::remove_file(cache_path);
            }
        }
        return Err(format!("新订阅校验失败，已恢复原缓存：{err}"));
    }
    Ok(true)
}

fn update_remote_include_resource(
    r: &ExternalResource,
    profile: &str,
    groups: &[PolicyGroup],
) -> Result<ResourceUpdate, String> {
    let bytes = fetch_remote_include_bytes(&r.raw_source)?;
    let profiles_dir = surge_profiles_dir();
    let hash = md5_hex(r.raw_source.as_bytes());
    let cache_path = r
        .local_file_path
        .clone()
        .unwrap_or_else(|| profiles_dir.join(".managed").join(format!("{hash}.conf")));
    let profile_path = profiles_dir.join(format!("{profile}.conf"));
    let changed = apply_remote_include_bytes_with(&cache_path, &bytes, || {
        if profile_path.is_file() {
            let check = Command::new(SURGE_CLI_PATH)
                .args(["--check", &profile_path.to_string_lossy()])
                .output()
                .map_err(|e| e.to_string())?;
            check_update_output(&check, &[r.raw_source.as_str()])?;
        }
        let reload = Command::new(SURGE_CLI_PATH)
            .arg("reload")
            .output()
            .map_err(|e| e.to_string())?;
        check_update_output(&reload, &[r.raw_source.as_str()])
    })?;
    let list = fetch_external_resources_with_groups(profile, groups);
    let node_hint = list
        .iter()
        .find(|item| item.id == r.id)
        .and_then(|item| item.item_count)
        .map(|n| format!("（{n} 个节点）"))
        .unwrap_or_default();
    let message = if changed {
        format!("已更新订阅 {}{node_hint}", r.title)
    } else {
        format!("订阅 {} 已是最新{node_hint}", r.title)
    };
    Ok(ResourceUpdate {
        list,
        issues: HashMap::new(),
        message,
    })
}

pub fn update_external_resources(
    resource: Option<&ExternalResource>,
    profile: &str,
    groups: &[PolicyGroup],
) -> Result<ResourceUpdate, String> {
    if super::mihomo::is_mihomo_backend() {
        return super::mihomo::update_external_resources(resource, profile, groups);
    }
    if !has_surge_cli() {
        return Err("未找到 surge-cli".into());
    }
    if let Some(r) = resource.filter(|r| r.cli_key.is_none()) {
        if !r.is_local {
            return update_remote_include_resource(r, profile, groups);
        }
        let output = Command::new(SURGE_CLI_PATH)
            .arg("reload")
            .output()
            .map_err(|e| e.to_string())?;
        check_update_output(&output, &[r.raw_source.as_str()])?;
        let list = fetch_external_resources_with_groups(profile, groups);
        return Ok(ResourceUpdate {
            list,
            issues: HashMap::new(),
            message: format!("已重新加载 {}", r.title),
        });
    }

    let key = resource.and_then(|r| r.cli_key.as_deref());
    let read = || {
        let json = read_external_list().ok_or("无法读取 Surge 资源状态")?;
        let parsed = serde_json::from_str::<RawExternalList>(&json)
            .map_err(|_| "无法解析 Surge 资源状态")?;
        Ok::<_, String>((json, parsed.defines))
    };
    let (_, mut targets) = read()?;
    targets.retain(|d| key.map_or(!d.local, |k| d.key == k));
    if targets.is_empty() {
        return Err("未找到可更新的资源".into());
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["external-resource", "update", key.unwrap_or("all")])
        .output()
        .map_err(|e| e.to_string())?;
    let sources = targets.iter().map(|d| d.path.as_str()).collect::<Vec<_>>();
    check_update_output(&output, &sources)?;

    // Poll only the CLI metadata. Parse caches and rule hits once at the end.
    let mut attempts = 0;
    let (json, check) = loop {
        let (json, latest) = read()?;
        let check = check_updates(&targets, &latest)?;
        if check.pending() == 0 || attempts >= 8 {
            break (json, check);
        }
        attempts += 1;
        std::thread::sleep(std::time::Duration::from_millis(500));
    };
    let message = if let Some(r) = resource {
        if let Some(reason) = check.issues.get(&r.id) {
            return Err(reason.clone());
        }
        format!("已更新 {}", r.title)
    } else {
        check.summary(targets.len())
    };
    let list = build_external_resources(
        profile,
        groups,
        &surge_profiles_dir(),
        &surge_external_cache_dir(),
        Some(&json),
        &fetch_ruleset_hit_counts(),
        now_unix_secs(),
    );
    Ok(ResourceUpdate {
        list,
        issues: check.issues,
        message,
    })
}

fn check_update_output(output: &std::process::Output, sources: &[&str]) -> Result<(), String> {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines = stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let detail = if output.status.success() {
        let Some(line) = lines.find(|line| {
            let lower = line.to_ascii_lowercase();
            ["error:", "failed:", "update failed:", "更新失败", "错误："]
                .iter()
                .any(|prefix| lower.starts_with(prefix))
                || lower == "failed"
                || lower == "update failed"
        }) else {
            return Ok(());
        };
        line
    } else {
        lines.next().unwrap_or("Surge 未返回错误详情")
    };
    let mut message = detail.to_owned();
    for source in sources.iter().filter(|s| !s.is_empty()) {
        message = message.replace(*source, "该资源");
    }
    Err(format!("更新失败：{message}"))
}

pub fn load_resource_preview(
    resource: &ExternalResource,
    mask_secrets: bool,
    max_lines: usize,
) -> Result<ResourceContentPreview, String> {
    let Some(path) = resource.local_file_path.as_deref() else {
        return Err("未找到本地文件或 Surge 缓存，请先更新该资源".to_string());
    };
    let meta = fs::metadata(path).map_err(|e| format!("无法读取文件信息: {e}"))?;
    let file = File::open(path).map_err(|e| format!("无法打开文件: {e}"))?;
    let reader = BufReader::new(file);

    let is_proxy = resource.is_proxy_source();
    let is_full_conf = resource.source_kind == ResourceSourceKind::Include;
    let mut total_lines = 0usize;
    let mut effective_entries = 0usize;
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut preview_lines = Vec::new();
    let mut sample_domain: Option<String> = None;
    let mut in_proxy_section = !is_full_conf;

    for line in reader.lines().map_while(Result::ok) {
        total_lines += 1;
        let trimmed = line.trim();
        let is_comment = trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("//")
            || trimmed.starts_with(';');

        if is_full_conf && trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_proxy_section = trimmed.eq_ignore_ascii_case("[Proxy]");
        }

        if !is_comment {
            if is_proxy {
                if in_proxy_section {
                    if let Some((_, rhs)) = trimmed.split_once('=') {
                        effective_entries += 1;
                        let proto = normalize_protocol(rhs.split(',').next().unwrap_or(""));
                        *counts.entry(proto).or_insert(0) += 1;
                    }
                }
            } else {
                effective_entries += 1;
                let parts: Vec<&str> = trimmed.split(',').map(str::trim).collect();
                let kind = parts
                    .first()
                    .copied()
                    .unwrap_or("RULE")
                    .to_ascii_uppercase();
                if kind.chars().all(|c| c.is_ascii_uppercase() || c == '-') && !kind.is_empty() {
                    *counts.entry(kind.clone()).or_insert(0) += 1;
                    if sample_domain.is_none()
                        && matches!(kind.as_str(), "DOMAIN" | "DOMAIN-SUFFIX")
                    {
                        if let Some(val) = parts.get(1) {
                            let clean = val.trim_matches('"').trim_start_matches('.');
                            if clean.contains('.') && !clean.contains('*') && clean.len() < 80 {
                                sample_domain = Some(clean.to_string());
                            }
                        }
                    }
                } else {
                    // Bare domain-set line like `.google.com`
                    *counts.entry("DOMAIN-SET".to_string()).or_insert(0) += 1;
                    if sample_domain.is_none() {
                        let clean = trimmed.trim_start_matches('.');
                        if clean.contains('.') && !clean.contains(['*', ' ', '/']) {
                            sample_domain = Some(clean.to_string());
                        }
                    }
                }
            }
        }

        if preview_lines.len() < max_lines {
            let rendered = if mask_secrets && is_proxy {
                redact_preview_line(&line)
            } else {
                line
            };
            preview_lines.push(rendered);
        }
    }

    let mut type_breakdown: Vec<(String, usize)> = counts.into_iter().collect();
    type_breakdown.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    type_breakdown.truncate(4);

    Ok(ResourceContentPreview {
        total_lines,
        effective_entries,
        file_size_bytes: meta.len(),
        type_breakdown,
        preview_lines,
        sample_domain,
    })
}

fn redact_preview_line(line: &str) -> String {
    let mut out = line.to_string();
    // Mask proxy lines like `Name = ss, host, port, encrypt-method=..., password=secret`
    for key in [
        "password=",
        "passwd=",
        "psk=",
        "token=",
        "secret=",
        "username=",
        "obfs-password=",
    ] {
        if let Some(pos) = out.to_ascii_lowercase().find(key) {
            let val_start = pos + key.len();
            let val_end = out[val_start..]
                .find([',', ' ', '\t'])
                .map(|i| val_start + i)
                .unwrap_or(out.len());
            if val_end > val_start {
                out.replace_range(val_start..val_end, "•••");
            }
        }
    }
    if out.contains("://") {
        let mut rebuilt = Vec::new();
        for tok in out.split_whitespace() {
            if tok.contains("://") {
                rebuilt.push(format_masked_source_url(tok, true));
            } else {
                rebuilt.push(tok.to_string());
            }
        }
        out = rebuilt.join(" ");
    }
    out
}

pub fn reveal_in_finder(path: &Path) -> Result<(), String> {
    crate::platform::reveal_in_file_manager(path)
}

pub fn open_in_editor(path: &Path) -> Result<(), String> {
    crate::platform::open_in_editor(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successful_exit_does_not_hide_an_explicit_cli_error() {
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt;

        #[cfg(unix)]
        let ok_status = std::process::ExitStatus::from_raw(0);
        #[cfg(windows)]
        let ok_status = std::process::ExitStatus::from_raw(0);

        #[cfg(unix)]
        let err_status = std::process::ExitStatus::from_raw(256);
        #[cfg(windows)]
        let err_status = std::process::ExitStatus::from_raw(1);

        let mut output = std::process::Output {
            status: ok_status,
            stdout: b"Update failed: https://example.com/secret timeout".to_vec(),
            stderr: Vec::new(),
        };
        let message = check_update_output(&output, &["https://example.com/secret"]).unwrap_err();
        assert!(message.contains("timeout"));
        assert!(!message.contains("secret"));
        output.stdout = b"2 updated, 0 failed".to_vec();
        assert!(check_update_output(&output, &[]).is_ok());
        output.status = err_status;
        output.stderr = b"offline".to_vec();
        assert!(
            check_update_output(&output, &[])
                .unwrap_err()
                .contains("offline")
        );
    }

    #[test]
    fn update_checks_cached_failures_pending_and_retry_by_key() {
        let mut latest: Vec<RawExternalDefine> = serde_json::from_str(
            r#"[
            {"key":"a","path":"https://example.com/secret","ready":true,"updatedAt":10.1},
            {"key":"b","path":"b","ready":true,"updatedAt":10.1},
            {"key":"c","path":"c","ready":true,"updatedAt":10.1}
        ]"#,
        )
        .unwrap();
        let before = latest.clone();
        latest[0].error = Some("timeout https://example.com/secret".into());
        latest[1].updated_at = Some(10.2);
        latest.reverse();
        let check = check_updates(&before, &latest).unwrap();
        assert_eq!(check.summary(3), "1 项更新失败，1 项未确认");
        assert_eq!(check.issues["a"], "更新失败：timeout 该资源");
        assert!(!check.issues.contains_key("b"));
        assert!(check.issues["c"].contains("未变化"));
        latest[2].updating = true;
        latest[0].ready = false;
        let check = check_updates(&before, &latest).unwrap();
        assert!(check.issues["a"].contains("仍在更新"));
        assert!(check.issues["c"].contains("未就绪"));
        for item in &mut latest {
            item.ready = true;
            item.updating = false;
            item.error = None;
            item.updated_at = Some(11.);
        }
        let check = check_updates(&before, &latest).unwrap();
        assert!(check.issues.is_empty());
        assert_eq!(check.summary(3), "已更新 3 项外部资源");
        assert!(check_updates(&before, &latest[..2]).is_err());
    }

    #[test]
    fn md5_matches_rfc1321_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_hex(b"https://testingcf.jsdelivr.net/gh/blackmatrix7/ios_rule_script@master/rule/Clash/ChinaMedia/ChinaMedia.list"),
            "8572c406213411b4602056488b06420b"
        );
    }

    #[test]
    fn relative_time_and_stale_detection() {
        let now = 1_800_000_000u64;
        assert_eq!(format_relative_time(Some(now - 12), now, false), "刚刚");
        assert_eq!(format_relative_time(Some(now - 840), now, false), "14m 前");
        assert_eq!(format_relative_time(Some(now - 7200), now, false), "2h 前");
        assert_eq!(
            format_relative_time(Some(now - 4 * 86_400), now, false),
            "4天前"
        );
        assert_eq!(format_relative_time(None, now, true), "local");
        assert_eq!(
            compute_sync_state(false, false, true, false, None, Some(now - 4 * 86_400), now),
            ResourceSyncState::Stale { days: 4 }
        );
        assert_eq!(
            compute_sync_state(false, false, true, true, None, Some(now - 4 * 86_400), now),
            ResourceSyncState::Updating
        );
        assert_eq!(
            compute_sync_state(
                false,
                false,
                false,
                false,
                Some("HTTP 404".into()),
                Some(now),
                now
            ),
            ResourceSyncState::Failed {
                message: "HTTP 404".into()
            }
        );
    }

    #[test]
    fn masked_source_url_preserves_privacy() {
        assert_eq!(
            format_masked_source_url("https://sub.example.net/link/secret-token?flag=1", true),
            "https://sub.example.net/••••••"
        );
        assert_eq!(
            format_masked_source_url(
                "https://testingcf.jsdelivr.net/gh/user/repo/Google.list",
                false
            ),
            "https://testingcf.jsdelivr.net/…/Google.list"
        );
        assert_eq!(
            format_masked_source_url("XFX-20261217.list", true),
            "XFX-20261217.list"
        );
    }

    #[test]
    fn builds_resources_with_bindings_counts_hits_and_preview() {
        let tmp = tempfile::tempdir().unwrap();
        let profiles = tmp.path().join("Profiles");
        let managed = profiles.join(".managed");
        let cache = tmp.path().join("Cache");
        fs::create_dir_all(&managed).unwrap();
        fs::create_dir_all(&cache).unwrap();

        let sub_url = "https://sub.example.net/api/v1/client/subscribe?token=secret123";
        let ruleset_url = "https://testingcf.jsdelivr.net/gh/test/rules/Google.list";

        fs::write(
            profiles.join("Test.conf"),
            format!(
                "[Proxy]\n#!include {sub_url}\n[Proxy Group]\nProxy = select, include-all-proxies=true\nAI = select, Proxy, include-all-proxies=true\n小飞象 = select, policy-path=XFX.list\n[Rule]\n#!include SurgePilot.dconf\n"
            ),
        )
        .unwrap();
        fs::write(
            profiles.join("SurgePilot.dconf"),
            format!("[Rule]\nRULE-SET,LAN,DIRECT\nRULE-SET,{ruleset_url},Proxy,no-resolve\nFINAL,Proxy\n"),
        )
        .unwrap();
        fs::write(
            profiles.join("XFX.list"),
            "# local proxy list\nHK-01 = ss, 1.2.3.4, 443, encrypt-method=aes-256-gcm, password=topsecret\nJP-01 = trojan, 5.6.7.8, 443, password=xyz\n",
        )
        .unwrap();
        fs::write(
            managed.join(format!("{}.conf", md5_hex(sub_url.as_bytes()))),
            "[Proxy]\nUS-01 = snell, 9.9.9.9, 1000, psk=secretpsk\nSG-01 = vmess, 8.8.8.8, 443, username=abc\n",
        )
        .unwrap();
        fs::write(
            cache.join(md5_hex(ruleset_url.as_bytes())),
            "# Google rules\nDOMAIN-SUFFIX,google.com\nDOMAIN,www.google.com\nIP-CIDR,8.8.8.0/24\n",
        )
        .unwrap();

        let now = 1_800_000_000u64;
        let raw_json = format!(
            r#"{{"defines":[{{"key":"k_rs","path":"{ruleset_url}","type":"ruleset","local":false,"ready":true,"updating":false,"updatedAt":{}}},{{"key":"k_xfx","path":"XFX.list","type":"policy-group","local":true,"ready":true,"updating":false}}]}}"#,
            now - 300
        );
        let usage = format!(
            "Rule usage:\n  128  RULE-SET,{ruleset_url}\n   40  DOMAIN-SUFFIX,github.com\n"
        );
        let hits = parse_ruleset_hit_counts(&usage);
        let groups = vec![PolicyGroup {
            id: "小飞象".into(),
            label: "小飞象".into(),
            kind: "select".into(),
            selected_node: "HK-01".into(),
            options: vec!["HK-01".into(), "JP-01".into()],
        }];

        let items = build_external_resources(
            "Test",
            &groups,
            &profiles,
            &cache,
            Some(&raw_json),
            &hits,
            now,
        );
        assert_eq!(items.len(), 3);

        // 1) Airport #!include
        let inc = &items[0];
        assert_eq!(inc.title, "sub.example.net");
        assert_eq!(inc.item_count, Some(2));
        assert_eq!(inc.bound_policies, vec!["Proxy", "AI"]);
        assert_eq!(inc.url_masked, "https://sub.example.net/••••••");

        // 2) Local policy-path XFX.list
        let xfx = &items[1];
        assert_eq!(xfx.title, "XFX.list");
        assert_eq!(xfx.cli_key.as_deref(), Some("k_xfx"));
        assert_eq!(xfx.item_count, Some(2));
        assert_eq!(xfx.bound_policies, vec!["小飞象"]);
        assert_eq!(xfx.nodes[0].active_in_groups, vec!["小飞象"]);
        let xfx_preview = load_resource_preview(xfx, true, 20).unwrap();
        assert!(
            xfx_preview
                .preview_lines
                .iter()
                .all(|l| !l.contains("topsecret"))
        );
        assert!(
            xfx_preview
                .preview_lines
                .iter()
                .any(|l| l.contains("password=•••"))
        );

        // 3) Remote ruleset Google.list
        let rs = &items[2];
        assert_eq!(rs.title, "Google.list");
        assert_eq!(rs.cli_key.as_deref(), Some("k_rs"));
        assert_eq!(rs.item_count, Some(3));
        assert_eq!(rs.hit_count, 128);
        assert_eq!(rs.bound_policies, vec!["Proxy"]);
        assert_eq!(rs.rule_flags, "no-resolve");
        assert_eq!(rs.relative_updated_label(now), "5m 前");
        let rs_preview = load_resource_preview(rs, true, 20).unwrap();
        assert_eq!(rs_preview.effective_entries, 3);
        assert_eq!(rs_preview.sample_domain.as_deref(), Some("google.com"));
    }

    #[test]
    fn format_unix_with_offset_is_accurate() {
        // 2026-12-18 20:04:01 +08:00 == 1797595441
        assert_eq!(
            format_unix_with_offset(1_797_595_441, 8 * 3600),
            "2026-12-18 20:04:01"
        );
    }

    #[test]
    fn offline_fallback_parses_profile_without_cli() {
        let tmp = tempfile::tempdir().unwrap();
        let profiles = tmp.path().join("Profiles");
        let cache = tmp.path().join("Cache");
        fs::create_dir_all(&profiles).unwrap();
        fs::create_dir_all(&cache).unwrap();

        let rs_url = "https://testingcf.jsdelivr.net/gh/test/rules/Apple.list";
        fs::write(
            profiles.join("Offline.conf"),
            format!(
                "[Proxy Group]\nLocalGroup = select, policy-path=LocalNodes.list\n[Rule]\nRULE-SET,LAN,DIRECT\nRULE-SET,SYSTEM,DIRECT\nRULE-SET,{rs_url},DIRECT\n"
            ),
        )
        .unwrap();
        fs::write(
            profiles.join("LocalNodes.list"),
            "SG-01 = ss, 1.1.1.1, 443, encrypt-method=aes-128-gcm, password=secret\n",
        )
        .unwrap();
        fs::write(
            cache.join(md5_hex(rs_url.as_bytes())),
            ".apple.com\n.icloud.com\n# comment\n",
        )
        .unwrap();

        let items = build_external_resources(
            "Offline",
            &[],
            &profiles,
            &cache,
            None,
            &HashMap::new(),
            1_800_000_000,
        );
        // LAN & SYSTEM are built-in and excluded; 1 local proxy list + 1 remote ruleset remain.
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "LocalNodes.list");
        assert_eq!(items[0].item_count, Some(1));
        assert_eq!(items[1].title, "Apple.list");
        assert_eq!(items[1].bound_policies, vec!["DIRECT"]);
        let preview = load_resource_preview(&items[1], true, 20).unwrap();
        assert_eq!(preview.effective_entries, 2);
        assert_eq!(preview.sample_domain.as_deref(), Some("apple.com"));
        assert_eq!(preview.type_breakdown[0].0, "DOMAIN-SET");
    }

    #[test]
    fn preview_errors_gracefully_when_cache_missing() {
        let missing = ExternalResource {
            id: "missing".into(),
            cli_key: Some("k".into()),
            category: ResourceCategory::RuleSet,
            source_kind: ResourceSourceKind::RemoteRuleset,
            type_badge: "远程 .list".into(),
            kind_subtitle: "外部规则集".into(),
            is_local: false,
            title: "Missing.list".into(),
            raw_source: "https://example.com/Missing.list".into(),
            url_masked: "https://example.com/…/Missing.list".into(),
            local_file_path: None,
            sync_state: ResourceSyncState::Failed {
                message: "HTTP 404".into(),
            },
            updated_at_ts: None,
            updated_at_full: "未知".into(),
            bound_policies: vec!["Proxy".into()],
            rule_flags: String::new(),
            rule_order: Some(1),
            item_count: None,
            file_size_bytes: None,
            hit_count: 0,
            nodes: Vec::new(),
            from_module: None,
        };
        assert!(load_resource_preview(&missing, true, 20).is_err());
    }

    #[test]
    fn validates_remote_include_body_rejects_empty_and_html_and_accepts_surge_conf() {
        let empty_err = validate_remote_include_body(b"").unwrap_err();
        assert!(empty_err.contains("空内容"), "{empty_err}");

        let html_err = validate_remote_include_body(b"<!DOCTYPE html><html><body>blocked</body></html>").unwrap_err();
        assert!(html_err.contains("HTML"), "{html_err}");

        let garbage_err = validate_remote_include_body(b"invalid token").unwrap_err();
        assert!(garbage_err.contains("[Proxy]"), "{garbage_err}");

        let ok = validate_remote_include_body(b"[Proxy]\nHK = ss, 1.2.3.4, 443\n").unwrap();
        assert!(ok.contains("[Proxy]"));
    }

    #[test]
    fn applies_remote_include_update_with_unchanged_skip_and_rollback_on_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join(".managed/abc.conf");
        let v1 = b"[Proxy]\nHK-01 = ss, 1.2.3.4, 443\n";
        let v2 = b"[Proxy]\nHK-01 = ss, 1.2.3.4, 443\nJP-01 = ss, 5.6.7.8, 443\n";

        // First write applies and runs reload callback.
        let mut reloads = 0;
        let changed = apply_remote_include_bytes_with(&cache, v1, || {
            reloads += 1;
            Ok(())
        })
        .unwrap();
        assert!(changed);
        assert_eq!(reloads, 1);
        assert_eq!(fs::read(&cache).unwrap(), v1);

        // Identical content skips reload and returns Ok(false).
        let changed_same = apply_remote_include_bytes_with(&cache, v1, || {
            reloads += 1;
            Ok(())
        })
        .unwrap();
        assert!(!changed_same);
        assert_eq!(reloads, 1);

        // Validation failure rolls back to v1 cleanly.
        let err = apply_remote_include_bytes_with(&cache, v2, || Err("syntax error".into()))
            .unwrap_err();
        assert!(err.contains("已恢复原缓存"), "{err}");
        assert_eq!(fs::read(&cache).unwrap(), v1);

        // Valid v2 updates cache and triggers reload.
        let changed_v2 = apply_remote_include_bytes_with(&cache, v2, || {
            reloads += 1;
            Ok(())
        })
        .unwrap();
        assert!(changed_v2);
        assert_eq!(reloads, 2);
        assert_eq!(fs::read(&cache).unwrap(), v2);
    }
}
