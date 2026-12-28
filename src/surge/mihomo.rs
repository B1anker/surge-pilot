pub mod convert;
pub mod core;
pub mod http;
pub mod import;
pub mod yaml;

use super::resources::{
    ExternalResource, ProxyNodePreview, ResourceCategory, ResourceSourceKind, ResourceSyncState,
    ResourceUpdate, format_unix_local, now_unix_secs,
};
use super::{
    AppTrafficGroup, DnsLatencyReport, GlobalTrafficPeriods, HostTrafficStat, HourlyTrafficPoint,
    HourlyTrafficReport, PolicyGroup, PolicyTrafficStat, ProcessTrafficBreakdown,
    RecentTrafficSnapshot, RouteExplain, RuleType, RuleUsageStat, TrafficStatDb, TrafficSummary,
    WindowCounters, WindowPair, mask_sensitive_url, normalize_input, support,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SETTINGS_FILE: &str = "mihomo-settings.json";
const DEFAULT_API_URL: &str = "http://127.0.0.1:9090";
const DEFAULT_CONFIG_FILE: &str = "config.yaml";
const DEFAULT_DELAY_URL: &str = "http://www.gstatic.com/generate_204";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendKind {
    Surge,
    Mihomo,
}

/// Resolves which backend is active for this process.
///
/// Precedence:
/// 1. `SURGE_PILOT_BACKEND` env var (`mihomo` / `clash` / `flclash` vs `surge`)
/// 2. On macOS: `Surge` when `surge-cli` is installed, unless `mihomo-settings.json` explicitly sets `"prefer_mihomo": true`
/// 3. On Windows / Linux: always `Mihomo`
pub fn active_backend() -> BackendKind {
    if let Ok(raw) = std::env::var("SURGE_PILOT_BACKEND") {
        let lower = raw.trim().to_ascii_lowercase();
        if matches!(lower.as_str(), "mihomo" | "clash" | "flclash") {
            return BackendKind::Mihomo;
        }
        if lower == "surge" {
            return BackendKind::Surge;
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(saved) = read_saved_settings() {
            if saved.prefer_mihomo {
                return BackendKind::Mihomo;
            }
        }
        if super::has_surge_cli() {
            return BackendKind::Surge;
        }
        if read_saved_settings().is_some() {
            return BackendKind::Mihomo;
        }
        BackendKind::Surge
    }

    #[cfg(not(target_os = "macos"))]
    {
        BackendKind::Mihomo
    }
}

pub fn is_mihomo_backend() -> bool {
    active_backend() == BackendKind::Mihomo
}

pub fn backend_display_name() -> &'static str {
    match active_backend() {
        BackendKind::Surge => "Surge",
        BackendKind::Mihomo => "mihomo",
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct MihomoSettings {
    #[serde(default = "default_api_url")]
    pub api_url: String,
    #[serde(default)]
    pub secret: String,
    #[serde(default)]
    pub config_dir: String,
    #[serde(default = "default_config_file")]
    pub config_file: String,
    #[serde(default)]
    pub prefer_mihomo: bool,
    #[serde(default)]
    pub core_path: String,
}

fn default_api_url() -> String {
    DEFAULT_API_URL.to_string()
}

fn default_config_file() -> String {
    DEFAULT_CONFIG_FILE.to_string()
}

impl Default for MihomoSettings {
    fn default() -> Self {
        Self {
            api_url: default_api_url(),
            secret: String::new(),
            config_dir: default_mihomo_config_dir().to_string_lossy().into_owned(),
            config_file: default_config_file(),
            prefer_mihomo: cfg!(not(target_os = "macos")),
            core_path: String::new(),
        }
    }
}

fn settings_path() -> PathBuf {
    support().join(SETTINGS_FILE)
}

fn read_saved_settings() -> Option<MihomoSettings> {
    let bytes = fs::read(settings_path()).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Discovers a sensible default config directory for mihomo / FlClash / Clash clients.
pub fn default_mihomo_config_dir() -> PathBuf {
    let candidates = candidate_config_dirs();
    for dir in &candidates {
        if dir.join(DEFAULT_CONFIG_FILE).is_file() || dir.join("config.yml").is_file() {
            return dir.clone();
        }
    }
    support().join("mihomo")
}

fn candidate_config_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![support().join("mihomo")];
    if let Some(home) = crate::platform::home_dir() {
        #[cfg(target_os = "windows")]
        {
            if let Some(appdata) = std::env::var_os("APPDATA") {
                let roaming = PathBuf::from(appdata);
                dirs.push(roaming.join("com.follow.clash"));
                dirs.push(roaming.join("FlClash"));
                dirs.push(roaming.join("io.github.clash-verge-rev.clash-verge-rev"));
                dirs.push(roaming.join("mihomo"));
            }
            dirs.push(home.join(".config").join("mihomo"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            dirs.push(home.join(".config/mihomo"));
            dirs.push(home.join(".config/clash"));
            dirs.push(home.join(".config/flclash"));
        }
    }
    dirs
}

/// Loads effective mihomo settings, applying env overrides and auto-discovering
/// `external-controller` / `secret` from the active `config.yaml` when unset.
pub fn load_settings() -> MihomoSettings {
    let mut s = read_saved_settings().unwrap_or_default();
    if s.config_dir.trim().is_empty() {
        s.config_dir = default_mihomo_config_dir().to_string_lossy().into_owned();
    }
    if s.config_file.trim().is_empty() {
        s.config_file = DEFAULT_CONFIG_FILE.to_string();
    }
    if s.api_url.trim().is_empty() {
        s.api_url = DEFAULT_API_URL.to_string();
    }

    let env_dir = std::env::var("MIHOMO_CONFIG_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let env_file = std::env::var("MIHOMO_CONFIG_FILE")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let env_api = std::env::var("MIHOMO_API_URL")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let env_secret = std::env::var("MIHOMO_SECRET").ok();

    if let Some(d) = env_dir {
        s.config_dir = d;
    }
    if let Some(f) = env_file {
        s.config_file = f;
    }

    // Auto-read external-controller and secret from config.yaml if not explicitly overridden.
    let cfg_path = s.config_path();
    if let Ok(yaml_text) = fs::read_to_string(&cfg_path) {
        let (yaml_ctrl, yaml_secret) = yaml::extract_controller_info(&yaml_text);
        if env_api.is_none() && read_saved_settings().is_none() {
            if let Some(ctrl) = yaml_ctrl {
                s.api_url = ctrl;
            }
        }
        if env_secret.is_none() && s.secret.is_empty() {
            if let Some(sec) = yaml_secret {
                s.secret = sec;
            }
        }
    }

    if let Some(api) = env_api {
        s.api_url = api;
    }
    if let Some(sec) = env_secret {
        s.secret = sec;
    }
    s
}

pub fn save_settings(settings: &MihomoSettings) -> Result<(), String> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        crate::platform::create_private_dir(parent, true).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(path, bytes).map_err(|e| e.to_string())
}

impl MihomoSettings {
    pub fn config_dir_path(&self) -> PathBuf {
        PathBuf::from(&self.config_dir)
    }

    pub fn config_path(&self) -> PathBuf {
        let dir = self.config_dir_path();
        let primary = dir.join(&self.config_file);
        if primary.is_file() {
            return primary;
        }
        if self.config_file == "config.yaml" {
            let alt = dir.join("config.yml");
            if alt.is_file() {
                return alt;
            }
        }
        primary
    }

    pub fn profile_name(&self) -> String {
        self.config_path()
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("config")
            .to_string()
    }

    fn secret_opt(&self) -> Option<&str> {
        let t = self.secret.trim();
        (!t.is_empty()).then_some(t)
    }
}

pub fn config_dir() -> PathBuf {
    load_settings().config_dir_path()
}

pub fn config_file_path() -> PathBuf {
    load_settings().config_path()
}

pub fn active_profile_name() -> Option<String> {
    let s = load_settings();
    if s.config_path().is_file() || is_api_reachable_with(&s) {
        Some(s.profile_name())
    } else {
        None
    }
}

#[allow(dead_code)]
pub fn check_version() -> Result<String, String> {
    let s = load_settings();
    check_version_with(&s)
}

pub fn check_version_with(s: &MihomoSettings) -> Result<String, String> {
    let resp = http::request(
        &s.api_url,
        s.secret_opt(),
        "GET",
        "/version",
        None,
        Duration::from_secs(2),
    )?;
    if !(200..300).contains(&resp.status) {
        return Err(format!("mihomo API 返回 HTTP {}", resp.status));
    }
    let val: serde_json::Value = resp.json()?;
    Ok(val
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("mihomo")
        .to_string())
}

pub fn is_api_reachable() -> bool {
    let s = load_settings();
    is_api_reachable_with(&s)
}

pub fn is_api_reachable_with(s: &MihomoSettings) -> bool {
    check_version_with(s).is_ok()
}

/// Reloads the active config file in the running mihomo instance via `PUT /configs?force=true`.
pub fn reload_config(path: &Path) -> Result<(), String> {
    let s = load_settings();
    reload_config_with(&s, path)
}

pub fn reload_config_with(s: &MihomoSettings, path: &Path) -> Result<(), String> {
    let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    // Strip Windows verbatim `\\?\` prefix because Go/mihomo expects normal Windows paths.
    let path_str = abs.to_string_lossy();
    let clean_path = path_str.strip_prefix(r"\\?\").unwrap_or(&path_str);
    let body = serde_json::json!({ "path": clean_path }).to_string();

    let resp = http::request(
        &s.api_url,
        s.secret_opt(),
        "PUT",
        "/configs?force=true",
        Some(&body),
        Duration::from_secs(8),
    )?;
    if (200..300).contains(&resp.status) {
        Ok(())
    } else {
        let msg = resp.text();
        let detail = serde_json::from_str::<serde_json::Value>(&msg)
            .ok()
            .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(str::to_string))
            .unwrap_or(msg);
        Err(format!("mihomo 重载配置失败 (HTTP {}): {}", resp.status, detail.trim()))
    }
}

/// Fetches policy groups from mihomo `GET /proxies`, falling back to YAML `proxy-groups:` offline.
pub fn get_live_policy_groups() -> Vec<PolicyGroup> {
    let s = load_settings();
    get_live_policy_groups_with(&s)
}

pub fn get_live_policy_groups_with(s: &MihomoSettings) -> Vec<PolicyGroup> {
    if let Ok(resp) = http::request(
        &s.api_url,
        s.secret_opt(),
        "GET",
        "/proxies",
        None,
        Duration::from_secs(3),
    ) {
        if (200..300).contains(&resp.status) {
            if let Ok(val) = resp.json::<serde_json::Value>() {
                let groups = parse_proxies_json(&val, &s.config_path());
                if !groups.is_empty() {
                    return groups;
                }
            }
        }
    }

    if let Ok(yaml_text) = fs::read_to_string(s.config_path()) {
        return yaml::extract_proxy_groups(&yaml_text);
    }
    Vec::new()
}

fn parse_proxies_json(val: &serde_json::Value, config_path: &Path) -> Vec<PolicyGroup> {
    let Some(proxies) = val.get("proxies").and_then(|v| v.as_object()) else {
        return Vec::new();
    };

    // Preserve user's declared order from config.yaml when available.
    let yaml_order: Vec<String> = fs::read_to_string(config_path)
        .ok()
        .map(|text| {
            yaml::extract_proxy_groups(&text)
                .into_iter()
                .map(|g| g.id)
                .collect()
        })
        .unwrap_or_default();

    let mut groups = Vec::new();
    for (name, obj) in proxies {
        if name == "GLOBAL" {
            continue;
        }
        let kind = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let is_group = matches!(
            kind,
            "Selector" | "URLTest" | "Fallback" | "LoadBalance" | "Relay"
        ) || obj.get("all").is_some();
        if !is_group {
            continue;
        }
        let selected_node = obj
            .get("now")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let options: Vec<String> = obj
            .get("all")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        groups.push(PolicyGroup {
            id: name.clone(),
            label: name.clone(),
            kind: kind.to_string(),
            selected_node,
            options,
        });
    }

    groups.sort_by(|a, b| {
        let pos_a = yaml_order
            .iter()
            .position(|x| x == &a.id)
            .unwrap_or(usize::MAX);
        let pos_b = yaml_order
            .iter()
            .position(|x| x == &b.id)
            .unwrap_or(usize::MAX);
        pos_a.cmp(&pos_b).then_with(|| a.id.cmp(&b.id))
    });

    if !groups.is_empty() {
        if !groups.iter().any(|g| g.id == "DIRECT") {
            groups.push(PolicyGroup {
                id: "DIRECT".into(),
                label: "DIRECT".into(),
                kind: "内置直连".into(),
                selected_node: "直连本机网络".into(),
                options: Vec::new(),
            });
        }
        if !groups.iter().any(|g| g.id == "REJECT") {
            groups.push(PolicyGroup {
                id: "REJECT".into(),
                label: "REJECT".into(),
                kind: "内置拦截".into(),
                selected_node: "拒绝连接".into(),
                options: Vec::new(),
            });
        }
    }
    groups
}

/// Switches the active node inside a Selector policy group via `PUT /proxies/{group}`.
#[allow(dead_code)]
pub fn select_policy_group_option(group_name: &str, option: &str) -> Result<(), String> {
    let s = load_settings();
    let path = format!("/proxies/{}", http::encode_path_segment(group_name));
    let body = serde_json::json!({ "name": option }).to_string();
    let resp = http::request(
        &s.api_url,
        s.secret_opt(),
        "PUT",
        &path,
        Some(&body),
        Duration::from_secs(3),
    )?;
    if (200..300).contains(&resp.status) {
        Ok(())
    } else {
        Err(format!("切换节点失败 (HTTP {})", resp.status))
    }
}

/// Tests latency for all nodes in a policy group via `GET /group/{group}/delay`.
pub fn test_policy_group_latency(group_name: &str) -> Result<String, String> {
    let s = load_settings();
    test_policy_group_latency_with(&s, group_name)
}

pub fn test_policy_group_latency_with(
    s: &MihomoSettings,
    group_name: &str,
) -> Result<String, String> {
    let start = Instant::now();
    let path = format!(
        "/group/{}/delay?url={}&timeout=4000",
        http::encode_path_segment(group_name),
        http::encode_query_value(DEFAULT_DELAY_URL)
    );
    let resp = http::request(
        &s.api_url,
        s.secret_opt(),
        "GET",
        &path,
        None,
        Duration::from_secs(6),
    )?;
    let elapsed_ms = start.elapsed().as_millis();
    if !(200..300).contains(&resp.status) {
        return Err(format!("组测速失败 (HTTP {})", resp.status));
    }
    let map: HashMap<String, u64> = resp.json().unwrap_or_default();
    if map.is_empty() {
        return Ok(format!("测速完成（无响应节点）· 耗时 {elapsed_ms} ms"));
    }
    let best = map
        .iter()
        .filter(|(_, ms)| **ms > 0)
        .min_by_key(|(_, ms)| **ms);
    if let Some((node, ms)) = best {
        Ok(format!(
            "最快节点: {node} ({ms} ms) · 共 {} 节点 · 耗时 {elapsed_ms} ms",
            map.len()
        ))
    } else {
        Ok(format!("测速完成 · 共 {} 节点 · 耗时 {elapsed_ms} ms", map.len()))
    }
}

/// Explains how mihomo routes a domain by querying `GET /rules` (falling back to local YAML)
/// and matching against local cached rule-providers + `/proxies` group chain.
pub fn explain_domain(domain: &str) -> Result<RouteExplain, String> {
    let s = load_settings();
    explain_domain_with(&s, domain)
}

pub fn explain_domain_with(s: &MihomoSettings, domain: &str) -> Result<RouteExplain, String> {
    let clean = normalize_input(domain, RuleType::DomainSuffix);
    if clean.is_empty() {
        return Err("请输入有效域名".to_string());
    }

    let groups = get_live_policy_groups_with(s);
    let mut rules: Vec<(String, String, String)> = Vec::new();

    if let Ok(resp) = http::request(
        &s.api_url,
        s.secret_opt(),
        "GET",
        "/rules",
        None,
        Duration::from_secs(3),
    ) {
        if (200..300).contains(&resp.status) {
            if let Ok(val) = resp.json::<serde_json::Value>() {
                if let Some(arr) = val.get("rules").and_then(|v| v.as_array()) {
                    for item in arr {
                        let rtype = item
                            .get("type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let payload = item
                            .get("payload")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let proxy = item
                            .get("proxy")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        if !rtype.is_empty() && !proxy.is_empty() {
                            rules.push((rtype, payload, proxy));
                        }
                    }
                }
            }
        }
    }

    let yaml_text = fs::read_to_string(s.config_path()).unwrap_or_default();
    if rules.is_empty() && !yaml_text.is_empty() {
        let tpl = yaml::parse_mihomo_rules_template(&yaml_text);
        let rendered = yaml::render_mihomo_rules_body(&tpl, tpl.baseline.len(), &tpl.baseline, false, false);
        for line in rendered {
            let trimmed = line.trim();
            if let Some(item) = trimmed.strip_prefix("- ") {
                let clean_item = item
                    .split(" # ")
                    .next()
                    .unwrap_or(item)
                    .trim()
                    .trim_matches('\'')
                    .trim_matches('"');
                let parts: Vec<&str> = clean_item.split(',').collect();
                if parts.len() >= 3 {
                    rules.push((
                        parts[0].trim().to_string(),
                        parts[1].trim().to_string(),
                        parts[2].trim().to_string(),
                    ));
                } else if parts.len() == 2 && parts[0].trim().eq_ignore_ascii_case("MATCH") {
                    rules.push(("MATCH".into(), String::new(), parts[1].trim().to_string()));
                }
            }
        }
    }

    if rules.is_empty() {
        return Err("未连接到 mihomo API 且未找到本地配置文件".to_string());
    }

    let providers = yaml::extract_providers(&yaml_text);
    let provider_files = yaml::load_local_rule_provider_lines(&s.config_dir_path(), &providers);
    Ok(yaml::explain_domain_against_rules(
        &clean,
        &rules,
        &groups,
        &provider_files,
    ))
}

/// Queries mihomo's built-in DNS endpoint (`GET /dns/query?name=...&type=A`).
pub fn query_dns_ips(domain: &str) -> Result<(Vec<String>, u32), String> {
    let s = load_settings();
    query_dns_ips_with(&s, domain)
}

pub fn query_dns_ips_with(s: &MihomoSettings, domain: &str) -> Result<(Vec<String>, u32), String> {
    let path = format!(
        "/dns/query?name={}&type=A",
        http::encode_query_value(domain)
    );
    let started = Instant::now();
    let resp = http::request(
        &s.api_url,
        s.secret_opt(),
        "GET",
        &path,
        None,
        Duration::from_secs(3),
    )?;
    let elapsed_ms = started.elapsed().as_millis().max(1) as u32;
    if !(200..300).contains(&resp.status) {
        return Err(format!("mihomo DNS 查询失败 (HTTP {})", resp.status));
    }
    let val: serde_json::Value = resp.json()?;
    let mut ips = Vec::new();
    if let Some(arr) = val.get("Answer").and_then(|v| v.as_array()) {
        for item in arr {
            let rtype = item.get("type").and_then(|v| v.as_u64()).unwrap_or(0);
            if rtype == 1 || rtype == 28 {
                if let Some(data) = item.get("data").and_then(|v| v.as_str()) {
                    if !ips.iter().any(|x| x == data) {
                        ips.push(data.to_string());
                    }
                }
            }
        }
    }
    record_dns_latency_sample(elapsed_ms);
    Ok((ips, elapsed_ms))
}

fn dns_latency_samples() -> &'static Mutex<Vec<u32>> {
    static SAMPLES: OnceLock<Mutex<Vec<u32>>> = OnceLock::new();
    SAMPLES.get_or_init(|| Mutex::new(Vec::new()))
}

fn record_dns_latency_sample(ms: u32) {
    if let Ok(mut guard) = dns_latency_samples().lock() {
        guard.push(ms);
        if guard.len() > 64 {
            let drain = guard.len() - 64;
            guard.drain(0..drain);
        }
    }
}

/// Fetches DNS latency statistics for the Diagnostics view by probing mihomo's `/dns/query`.
pub fn fetch_dns_latency() -> Option<DnsLatencyReport> {
    let s = load_settings();
    if !is_api_reachable_with(&s) {
        return None;
    }
    // Collect a fresh sample if we have fewer than 3 samples so the Diagnostics chart populates immediately.
    let existing_len = dns_latency_samples()
        .lock()
        .map(|g| g.len())
        .unwrap_or(0);
    if existing_len < 3 {
        for host in ["www.baidu.com", "github.com", "www.google.com"] {
            let _ = query_dns_ips_with(&s, host);
        }
    }
    let samples = dns_latency_samples().lock().ok()?.clone();
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.clone();
    sorted.sort_unstable();
    let min_ms = *sorted.first().unwrap_or(&0);
    let max_ms = *sorted.last().unwrap_or(&0);
    let median_ms = sorted[sorted.len() / 2];
    let avg_ms = (samples.iter().map(|&v| v as u64).sum::<u64>() / samples.len() as u64) as u32;
    Some(DnsLatencyReport {
        samples_ms: samples,
        min_ms,
        median_ms,
        max_ms,
        avg_ms,
    })
}

// ============================================================================
// Live Traffic & Session History Recorder (backed by mihomo GET /connections)
// ============================================================================

#[derive(Clone, Debug, Default)]
struct ConnRecord {
    process: String,
    host: String,
    policy: String,
    rule_type: String,
    rule_payload: String,
    up: u64,
    down: u64,
    start_hhmm: String,
}

#[derive(Default)]
struct SessionTrafficState {
    started_at_label: String,
    last_poll_at: Option<Instant>,
    last_total_up: u64,
    last_total_down: u64,
    up_rate_bps: u64,
    down_rate_bps: u64,
    seen_conns: HashMap<String, ConnRecord>,
    /// Per-hour `(direct_bytes, proxied_bytes)` indexed by `HH:00`.
    hourly_buckets: HashMap<String, (u64, u64)>,
}

fn traffic_state() -> &'static Mutex<SessionTrafficState> {
    static STATE: OnceLock<Mutex<SessionTrafficState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(SessionTrafficState::default()))
}

#[derive(serde::Deserialize)]
struct MihomoConnectionsPayload {
    #[serde(rename = "downloadTotal", default)]
    download_total: u64,
    #[serde(rename = "uploadTotal", default)]
    upload_total: u64,
    #[serde(default)]
    connections: Option<Vec<MihomoConn>>,
}

#[derive(serde::Deserialize)]
struct MihomoConn {
    #[serde(default)]
    id: String,
    #[serde(default)]
    upload: u64,
    #[serde(default)]
    download: u64,
    #[serde(default)]
    start: String,
    #[serde(default)]
    chains: Vec<String>,
    #[serde(default)]
    rule: String,
    #[serde(rename = "rulePayload", default)]
    rule_payload: String,
    #[serde(default)]
    metadata: MihomoConnMetadata,
}

#[derive(Default, serde::Deserialize)]
struct MihomoConnMetadata {
    #[serde(default)]
    host: String,
    #[serde(rename = "destinationIP", default)]
    destination_ip: String,
    #[serde(default)]
    process: String,
    #[serde(rename = "processPath", default)]
    process_path: String,
}

fn extract_hhmm_from_rfc3339(ts: &str) -> String {
    if let Some((_, time_part)) = ts.split_once('T') {
        if time_part.len() >= 5 {
            return time_part[..5].to_string();
        }
    }
    String::new()
}

fn current_hour_bucket_label() -> String {
    let full = format_unix_local(now_unix_secs());
    // `YYYY-MM-DD HH:MM:SS` -> `HH:00`
    full.split_whitespace()
        .nth(1)
        .and_then(|t| t.get(0..2))
        .map(|h| format!("{h}:00"))
        .unwrap_or_else(|| "00:00".to_string())
}

fn poll_connections_with(s: &MihomoSettings) -> Option<()> {
    let resp = http::request(
        &s.api_url,
        s.secret_opt(),
        "GET",
        "/connections",
        None,
        Duration::from_secs(2),
    )
    .ok()?;
    if !(200..300).contains(&resp.status) {
        return None;
    }
    let payload: MihomoConnectionsPayload = resp.json().ok()?;
    ingest_connections_payload(payload);
    Some(())
}

fn ingest_connections_payload(payload: MihomoConnectionsPayload) {
    let now = Instant::now();
    let hour_label = current_hour_bucket_label();
    let Ok(mut st) = traffic_state().lock() else {
        return;
    };

    if st.started_at_label.is_empty() {
        st.started_at_label = format_unix_local(now_unix_secs());
    }

    if let Some(prev) = st.last_poll_at {
        let dt = now.duration_since(prev).as_secs_f64().max(0.2);
        let d_up = payload.upload_total.saturating_sub(st.last_total_up);
        let d_down = payload.download_total.saturating_sub(st.last_total_down);
        st.up_rate_bps = (d_up as f64 / dt) as u64;
        st.down_rate_bps = (d_down as f64 / dt) as u64;
    }
    st.last_poll_at = Some(now);
    st.last_total_up = payload.upload_total;
    st.last_total_down = payload.download_total;

    let mut delta_direct = 0u64;
    let mut delta_proxy = 0u64;

    for conn in payload.connections.unwrap_or_default() {
        let host = if !conn.metadata.host.is_empty() {
            conn.metadata.host
        } else {
            conn.metadata.destination_ip
        };
        let process = if !conn.metadata.process_path.is_empty() {
            conn.metadata.process_path
        } else if !conn.metadata.process.is_empty() {
            conn.metadata.process
        } else {
            "未知进程".to_string()
        };
        // In mihomo, `chains` is ordered from leaf node to top-level policy group, so `last()` is the matched group/policy.
        let policy = conn
            .chains
            .last()
            .cloned()
            .unwrap_or_else(|| "DIRECT".to_string());
        let start_hhmm = extract_hhmm_from_rfc3339(&conn.start);

        let (prev_up, prev_down) = st
            .seen_conns
            .get(&conn.id)
            .map(|c| (c.up, c.down))
            .unwrap_or((0, 0));
        let added = conn
            .upload
            .saturating_sub(prev_up)
            .saturating_add(conn.download.saturating_sub(prev_down));
        if policy.eq_ignore_ascii_case("DIRECT") {
            delta_direct = delta_direct.saturating_add(added);
        } else {
            delta_proxy = delta_proxy.saturating_add(added);
        }

        let key = if conn.id.is_empty() {
            format!("{process}|{host}|{policy}")
        } else {
            conn.id
        };
        st.seen_conns.insert(
            key,
            ConnRecord {
                process,
                host,
                policy,
                rule_type: conn.rule,
                rule_payload: conn.rule_payload,
                up: conn.upload,
                down: conn.download,
                start_hhmm,
            },
        );
    }

    // Keep memory bounded across long sessions.
    if st.seen_conns.len() > 2000 {
        let mut keys: Vec<(String, u64)> = st
            .seen_conns
            .iter()
            .map(|(k, v)| (k.clone(), v.up.saturating_add(v.down)))
            .collect();
        keys.sort_by_key(|(_, b)| *b);
        for (k, _) in keys.into_iter().take(500) {
            st.seen_conns.remove(&k);
        }
    }

    let entry = st.hourly_buckets.entry(hour_label).or_insert((0, 0));
    entry.0 = entry.0.saturating_add(delta_direct);
    entry.1 = entry.1.saturating_add(delta_proxy);
}

pub fn fetch_live_traffic_snapshot() -> RecentTrafficSnapshot {
    let s = load_settings();
    let _ = poll_connections_with(&s);
    let Ok(st) = traffic_state().lock() else {
        return RecentTrafficSnapshot::default();
    };
    build_recent_snapshot(&st)
}

fn build_recent_snapshot(st: &SessionTrafficState) -> RecentTrafficSnapshot {
    let mut proc_map: HashMap<String, HashMap<String, HostTrafficStat>> = HashMap::new();
    let mut oldest = String::new();
    let mut newest = String::new();

    for rec in st.seen_conns.values() {
        if !rec.start_hhmm.is_empty() {
            if oldest.is_empty() || rec.start_hhmm < oldest {
                oldest = rec.start_hhmm.clone();
            }
            if newest.is_empty() || rec.start_hhmm > newest {
                newest = rec.start_hhmm.clone();
            }
        }
        let hosts = proc_map.entry(rec.process.clone()).or_default();
        let entry = hosts
            .entry(rec.host.clone())
            .or_insert_with(|| HostTrafficStat {
                host: rec.host.clone(),
                hits: 0,
                up_bytes: 0,
                down_bytes: 0,
            });
        entry.hits += 1;
        entry.up_bytes = entry.up_bytes.saturating_add(rec.up);
        entry.down_bytes = entry.down_bytes.saturating_add(rec.down);
    }

    let mut groups: Vec<AppTrafficGroup> = proc_map
        .into_iter()
        .map(|(process, hosts_map)| {
            let mut hosts: Vec<HostTrafficStat> = hosts_map.into_values().collect();
            hosts.sort_by(|a, b| {
                b.total_bytes()
                    .cmp(&a.total_bytes())
                    .then_with(|| b.hits.cmp(&a.hits))
            });
            let total_hits = hosts.iter().map(|h| h.hits).sum();
            let up_bytes = hosts.iter().map(|h| h.up_bytes).sum();
            let down_bytes = hosts.iter().map(|h| h.down_bytes).sum();
            AppTrafficGroup {
                process,
                total_hits,
                up_bytes,
                down_bytes,
                hosts,
            }
        })
        .collect();
    groups.sort_by(|a, b| {
        b.total_bytes()
            .cmp(&a.total_bytes())
            .then_with(|| b.total_hits.cmp(&a.total_hits))
    });

    RecentTrafficSnapshot {
        groups,
        request_count: st.seen_conns.len(),
        oldest_time: oldest,
        newest_time: newest,
    }
}

pub fn fetch_traffic_summary() -> Option<TrafficSummary> {
    let s = load_settings();
    poll_connections_with(&s)?;
    let st = traffic_state().lock().ok()?;
    let mut direct_bytes = 0u64;
    let mut proxy_bytes = 0u64;
    for rec in st.seen_conns.values() {
        let total = rec.up.saturating_add(rec.down);
        if rec.policy.eq_ignore_ascii_case("DIRECT") {
            direct_bytes = direct_bytes.saturating_add(total);
        } else {
            proxy_bytes = proxy_bytes.saturating_add(total);
        }
    }
    Some(TrafficSummary {
        started_at: st.started_at_label.clone(),
        down_rate_bps: st.down_rate_bps,
        up_rate_bps: st.up_rate_bps,
        total_down_bytes: st.last_total_down,
        total_up_bytes: st.last_total_up,
        direct_bytes,
        proxy_bytes,
    })
}

pub fn fetch_hourly_traffic() -> Option<HourlyTrafficReport> {
    let s = load_settings();
    poll_connections_with(&s)?;
    let st = traffic_state().lock().ok()?;

    let mut hours: Vec<HourlyTrafficPoint> = st
        .hourly_buckets
        .iter()
        .map(|(h, &(d, p))| HourlyTrafficPoint {
            hour: h.clone(),
            total_bytes: d.saturating_add(p),
            direct_bytes: d,
            proxied_bytes: p,
        })
        .collect();
    hours.sort_by(|a, b| a.hour.cmp(&b.hour));

    let mut policy_totals: HashMap<String, u64> = HashMap::new();
    for rec in st.seen_conns.values() {
        let total = rec.up.saturating_add(rec.down);
        *policy_totals.entry(rec.policy.clone()).or_insert(0) += total;
    }
    let mut policies: Vec<PolicyTrafficStat> = policy_totals
        .into_iter()
        .map(|(policy, bytes)| PolicyTrafficStat { policy, bytes })
        .collect();
    policies.sort_by(|a, b| b.bytes.cmp(&a.bytes));

    Some(HourlyTrafficReport { hours, policies })
}

fn fill_all_windows(down: u64, up: u64) -> WindowCounters {
    let pair = WindowPair { down, up };
    WindowCounters {
        buckets: [pair; 8],
        last_month: WindowPair::default(),
        total_down: down,
        total_up: up,
    }
}

pub fn fetch_traffic_stat_db() -> TrafficStatDb {
    let s = load_settings();
    let _ = poll_connections_with(&s);
    let Ok(st) = traffic_state().lock() else {
        return TrafficStatDb::default();
    };

    let mut policy_map: HashMap<String, (u64, u64)> = HashMap::new();
    let mut proc_map: HashMap<String, (u64, u64)> = HashMap::new();
    for rec in st.seen_conns.values() {
        let pe = policy_map.entry(rec.policy.clone()).or_insert((0, 0));
        pe.0 = pe.0.saturating_add(rec.down);
        pe.1 = pe.1.saturating_add(rec.up);

        let pr = proc_map.entry(rec.process.clone()).or_insert((0, 0));
        pr.0 = pr.0.saturating_add(rec.down);
        pr.1 = pr.1.saturating_add(rec.up);
    }

    let mut policies: Vec<(String, WindowCounters)> = policy_map
        .into_iter()
        .map(|(k, (d, u))| (k, fill_all_windows(d, u)))
        .collect();
    policies.sort_by(|a, b| {
        (b.1.total_down + b.1.total_up).cmp(&(a.1.total_down + a.1.total_up))
    });

    let mut processes: Vec<(String, WindowCounters)> = proc_map
        .into_iter()
        .map(|(k, (d, u))| (k, fill_all_windows(d, u)))
        .collect();
    processes.sort_by(|a, b| {
        (b.1.total_down + b.1.total_up).cmp(&(a.1.total_down + a.1.total_up))
    });

    TrafficStatDb {
        global: fill_all_windows(st.last_total_down, st.last_total_up),
        policies,
        processes,
    }
}

#[allow(dead_code)]
pub fn fetch_global_traffic_periods() -> Option<GlobalTrafficPeriods> {
    let s = load_settings();
    poll_connections_with(&s)?;
    let st = traffic_state().lock().ok()?;
    Some(GlobalTrafficPeriods {
        m5_down: st.last_total_down,
        m5_up: st.last_total_up,
        m60_down: st.last_total_down,
        m60_up: st.last_total_up,
        h24_down: st.last_total_down,
        h24_up: st.last_total_up,
        today_down: st.last_total_down,
        today_up: st.last_total_up,
        month_down: st.last_total_down,
        month_up: st.last_total_up,
        total_down: st.last_total_down,
        total_up: st.last_total_up,
    })
}

#[allow(dead_code)]
pub fn fetch_process_host_breakdown() -> ProcessTrafficBreakdown {
    let snap = fetch_live_traffic_snapshot();
    let total_bytes: u64 = snap.groups.iter().map(AppTrafficGroup::total_bytes).sum();
    let app_count = snap.groups.len();
    ProcessTrafficBreakdown {
        today: snap.groups.clone(),
        month: snap.groups,
        today_app_count: app_count,
        month_app_count: app_count,
        today_total_bytes: total_bytes,
        month_total_bytes: total_bytes,
    }
}

pub fn fetch_rule_usage() -> Vec<RuleUsageStat> {
    let s = load_settings();
    let _ = poll_connections_with(&s);
    let Ok(st) = traffic_state().lock() else {
        return Vec::new();
    };
    let mut counts: HashMap<(String, String), u64> = HashMap::new();
    for rec in st.seen_conns.values() {
        if !rec.rule_type.is_empty() {
            *counts
                .entry((rec.rule_type.clone(), rec.rule_payload.clone()))
                .or_insert(0) += 1;
        }
    }
    let mut out: Vec<RuleUsageStat> = counts
        .into_iter()
        .map(|((rt, payload), hits)| {
            let normalized_rt = match rt.as_str() {
                "Domain" => "DOMAIN",
                "DomainSuffix" => "DOMAIN-SUFFIX",
                "DomainKeyword" => "DOMAIN-KEYWORD",
                "ProcessName" | "ProcessPath" => "PROCESS-NAME",
                other => other,
            };
            let rule_type = RuleType::from_surge_keyword(normalized_rt);
            let raw_rule = if payload.is_empty() {
                normalized_rt.to_string()
            } else {
                format!("{normalized_rt},{payload}")
            };
            RuleUsageStat {
                rule_type,
                value: payload,
                raw_rule,
                hits,
            }
        })
        .collect();
    out.sort_by(|a, b| b.hits.cmp(&a.hits));
    out
}

// ============================================================================
// External Resources / Providers (mihomo /providers/proxies & /providers/rules)
// ============================================================================

fn parse_iso_timestamp_approx(s: &str) -> Option<u64> {
    // Parse `YYYY-MM-DDTHH:MM:SS...` to approximate Unix epoch seconds.
    if s.len() < 19 {
        return None;
    }
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let m: u32 = s.get(5..7)?.parse().ok()?;
    let d: u32 = s.get(8..10)?.parse().ok()?;
    let hh: i64 = s.get(11..13)?.parse().ok()?;
    let mm: i64 = s.get(14..16)?.parse().ok()?;
    let ss: i64 = s.get(17..19)?.parse().ok()?;
    let days = days_from_civil(y, m, d);
    let secs = days * 86_400 + hh * 3600 + mm * 60 + ss;
    u64::try_from(secs).ok()
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

pub fn fetch_external_resources_with_groups(
    _profile: &str,
    groups: &[PolicyGroup],
) -> Vec<ExternalResource> {
    let s = load_settings();
    fetch_external_resources_for_settings(&s, groups)
}

pub fn fetch_external_resources_for_settings(
    s: &MihomoSettings,
    groups: &[PolicyGroup],
) -> Vec<ExternalResource> {
    let yaml_text = fs::read_to_string(s.config_path()).unwrap_or_default();
    let yaml_providers = yaml::extract_providers(&yaml_text);
    let cfg_dir = s.config_dir_path();

    let live_proxy_providers: serde_json::Map<String, serde_json::Value> = http::request(
        &s.api_url,
        s.secret_opt(),
        "GET",
        "/providers/proxies",
        None,
        Duration::from_secs(3),
    )
    .ok()
    .filter(|r| (200..300).contains(&r.status))
    .and_then(|r| r.json::<serde_json::Value>().ok())
    .and_then(|v| v.get("providers").and_then(|p| p.as_object()).cloned())
    .unwrap_or_default();

    let live_rule_providers: serde_json::Map<String, serde_json::Value> = http::request(
        &s.api_url,
        s.secret_opt(),
        "GET",
        "/providers/rules",
        None,
        Duration::from_secs(3),
    )
    .ok()
    .filter(|r| (200..300).contains(&r.status))
    .and_then(|r| r.json::<serde_json::Value>().ok())
    .and_then(|v| v.get("providers").and_then(|p| p.as_object()).cloned())
    .unwrap_or_default();

    // Index which policy groups reference each proxy node
    let mut node_groups: HashMap<String, Vec<String>> = HashMap::new();
    for g in groups {
        if !g.selected_node.is_empty() {
            node_groups
                .entry(g.selected_node.clone())
                .or_default()
                .push(g.id.clone());
        }
    }

    let mut items = Vec::new();
    let mut seen = HashSet::new();

    // 1. Proxy providers
    for yp in yaml_providers.iter().filter(|p| p.is_proxy) {
        seen.insert(format!("proxy:{}", yp.name));
        let live = live_proxy_providers.get(&yp.name);
        items.push(build_proxy_provider_resource(
            &yp.name,
            Some(yp),
            live,
            &cfg_dir,
            &node_groups,
        ));
    }
    for (name, live) in &live_proxy_providers {
        if name == "default" || seen.contains(&format!("proxy:{name}")) {
            continue;
        }
        let vehicle = live.get("vehicleType").and_then(|v| v.as_str()).unwrap_or("");
        if vehicle.eq_ignore_ascii_case("Compatible") {
            continue;
        }
        items.push(build_proxy_provider_resource(
            name,
            None,
            Some(live),
            &cfg_dir,
            &node_groups,
        ));
    }

    // 2. Rule providers
    for (order, yp) in yaml_providers.iter().filter(|p| !p.is_proxy).enumerate() {
        seen.insert(format!("rule:{}", yp.name));
        let live = live_rule_providers.get(&yp.name);
        items.push(build_rule_provider_resource(
            &yp.name,
            Some(yp),
            live,
            &cfg_dir,
            order + 1,
        ));
    }
    for (name, live) in &live_rule_providers {
        if seen.contains(&format!("rule:{name}")) {
            continue;
        }
        items.push(build_rule_provider_resource(
            name,
            None,
            Some(live),
            &cfg_dir,
            items.len() + 1,
        ));
    }

    items
}

fn resolve_provider_path(cfg_dir: &Path, raw: Option<&str>) -> Option<PathBuf> {
    let p = raw?;
    let path = if Path::new(p).is_absolute() {
        PathBuf::from(p)
    } else {
        cfg_dir.join(p.trim_start_matches("./"))
    };
    path.exists().then_some(path)
}

fn build_proxy_provider_resource(
    name: &str,
    yp: Option<&yaml::YamlProvider>,
    live: Option<&serde_json::Value>,
    cfg_dir: &Path,
    node_groups: &HashMap<String, Vec<String>>,
) -> ExternalResource {
    let raw_url = yp.and_then(|p| p.url.clone());
    let vehicle = live
        .and_then(|v| v.get("vehicleType").and_then(|s| s.as_str()))
        .unwrap_or(if raw_url.is_some() { "HTTP" } else { "File" });
    let is_local = vehicle.eq_ignore_ascii_case("File") && raw_url.is_none();
    let local_file_path = resolve_provider_path(cfg_dir, yp.and_then(|p| p.path.as_deref()));
    let file_size_bytes = local_file_path
        .as_ref()
        .and_then(|p| fs::metadata(p).ok().map(|m| m.len()));

    let updated_at_ts = live
        .and_then(|v| v.get("updatedAt").and_then(|s| s.as_str()))
        .and_then(parse_iso_timestamp_approx)
        .or_else(|| {
            local_file_path
                .as_ref()
                .and_then(|p| fs::metadata(p).ok())
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
        });

    let mut nodes = Vec::new();
    if let Some(arr) = live.and_then(|v| v.get("proxies").and_then(|p| p.as_array())) {
        for item in arr {
            let node_name = item
                .get("name")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let protocol = item
                .get("type")
                .and_then(|s| s.as_str())
                .unwrap_or("Proxy")
                .to_string();
            if !node_name.is_empty() {
                let active_in_groups = node_groups.get(&node_name).cloned().unwrap_or_default();
                nodes.push(ProxyNodePreview {
                    name: node_name,
                    protocol,
                    active_in_groups,
                });
            }
        }
    }

    let raw_source = raw_url
        .clone()
        .or_else(|| yp.and_then(|p| p.path.clone()))
        .unwrap_or_else(|| name.to_string());
    let url_masked = if is_local {
        raw_source.clone()
    } else {
        mask_sensitive_url(&raw_source)
    };

    ExternalResource {
        id: format!("proxy:{name}"),
        cli_key: Some(format!("proxy:{name}")),
        category: ResourceCategory::ProxySource,
        source_kind: if is_local {
            ResourceSourceKind::LocalList
        } else {
            ResourceSourceKind::Include
        },
        type_badge: "节点订阅".to_string(),
        kind_subtitle: format!("proxy-provider · {vehicle}"),
        is_local,
        title: name.to_string(),
        raw_source,
        url_masked,
        local_file_path,
        sync_state: if live.is_some() {
            ResourceSyncState::Ready
        } else {
            ResourceSyncState::Active
        },
        updated_at_ts,
        updated_at_full: updated_at_ts
            .map(format_unix_local)
            .unwrap_or_else(|| "未知".to_string()),
        bound_policies: Vec::new(),
        rule_flags: String::new(),
        rule_order: None,
        item_count: if !nodes.is_empty() {
            Some(nodes.len())
        } else {
            None
        },
        file_size_bytes,
        hit_count: 0,
        nodes,
        from_module: None,
    }
}

fn build_rule_provider_resource(
    name: &str,
    yp: Option<&yaml::YamlProvider>,
    live: Option<&serde_json::Value>,
    cfg_dir: &Path,
    order: usize,
) -> ExternalResource {
    let raw_url = yp.and_then(|p| p.url.clone());
    let vehicle = live
        .and_then(|v| v.get("vehicleType").and_then(|s| s.as_str()))
        .unwrap_or(if raw_url.is_some() { "HTTP" } else { "File" });
    let behavior = live
        .and_then(|v| v.get("behavior").and_then(|s| s.as_str()))
        .or_else(|| yp.and_then(|p| p.behavior.as_deref()))
        .unwrap_or("classical");
    let is_local = vehicle.eq_ignore_ascii_case("File") && raw_url.is_none();
    let local_file_path = resolve_provider_path(cfg_dir, yp.and_then(|p| p.path.as_deref()));
    let file_size_bytes = local_file_path
        .as_ref()
        .and_then(|p| fs::metadata(p).ok().map(|m| m.len()));
    let item_count = live
        .and_then(|v| v.get("ruleCount").and_then(|n| n.as_u64()))
        .map(|n| n as usize);
    let updated_at_ts = live
        .and_then(|v| v.get("updatedAt").and_then(|s| s.as_str()))
        .and_then(parse_iso_timestamp_approx);

    let raw_source = raw_url
        .clone()
        .or_else(|| yp.and_then(|p| p.path.clone()))
        .unwrap_or_else(|| name.to_string());
    let url_masked = if is_local {
        raw_source.clone()
    } else {
        mask_sensitive_url(&raw_source)
    };

    ExternalResource {
        id: format!("rule:{name}"),
        cli_key: Some(format!("rule:{name}")),
        category: ResourceCategory::RuleSet,
        source_kind: if is_local {
            ResourceSourceKind::LocalList
        } else {
            ResourceSourceKind::RemoteRuleset
        },
        type_badge: "规则集".to_string(),
        kind_subtitle: format!("rule-provider · {behavior}"),
        is_local,
        title: name.to_string(),
        raw_source,
        url_masked,
        local_file_path,
        sync_state: if live.is_some() {
            ResourceSyncState::Ready
        } else {
            ResourceSyncState::Active
        },
        updated_at_ts,
        updated_at_full: updated_at_ts
            .map(format_unix_local)
            .unwrap_or_else(|| "未知".to_string()),
        bound_policies: Vec::new(),
        rule_flags: String::new(),
        rule_order: Some(order),
        item_count,
        file_size_bytes,
        hit_count: 0,
        nodes: Vec::new(),
        from_module: None,
    }
}

/// Triggers provider update(s) via mihomo `PUT /providers/proxies/{name}` or `/providers/rules/{name}`.
pub fn update_external_resources(
    resource: Option<&ExternalResource>,
    profile: &str,
    groups: &[PolicyGroup],
) -> Result<ResourceUpdate, String> {
    let s = load_settings();
    update_external_resources_for_settings(&s, resource, profile, groups)
}

pub fn update_external_resources_for_settings(
    s: &MihomoSettings,
    resource: Option<&ExternalResource>,
    _profile: &str,
    groups: &[PolicyGroup],
) -> Result<ResourceUpdate, String> {
    if !is_api_reachable_with(s) {
        return Err(format!("无法连接 mihomo API ({})", s.api_url));
    }

    let current = fetch_external_resources_for_settings(s, groups);
    let targets: Vec<&ExternalResource> = if let Some(target) = resource {
        vec![target]
    } else {
        current.iter().filter(|r| !r.is_local).collect()
    };

    if targets.is_empty() {
        return Err("未找到可更新的 mihomo provider 资源".into());
    }

    let mut issues = HashMap::new();
    let mut updated_count = 0usize;

    for r in &targets {
        let key = r.cli_key.as_deref().unwrap_or(r.id.as_str());
        let endpoint = if let Some(name) = key.strip_prefix("proxy:") {
            format!("/providers/proxies/{}", http::encode_path_segment(name))
        } else if let Some(name) = key.strip_prefix("rule:") {
            format!("/providers/rules/{}", http::encode_path_segment(name))
        } else {
            continue;
        };

        match http::request(
            &s.api_url,
            s.secret_opt(),
            "PUT",
            &endpoint,
            None,
            Duration::from_secs(15),
        ) {
            Ok(resp) if (200..300).contains(&resp.status) => {
                updated_count += 1;
            }
            Ok(resp) => {
                issues.insert(
                    r.id.clone(),
                    format!("更新失败 (HTTP {})", resp.status),
                );
            }
            Err(e) => {
                issues.insert(r.id.clone(), format!("更新失败：{e}"));
            }
        }
    }

    let list = fetch_external_resources_for_settings(s, groups);
    if let Some(target) = resource {
        if let Some(reason) = issues.get(&target.id) {
            return Err(reason.clone());
        }
        return Ok(ResourceUpdate {
            list,
            issues,
            message: format!("已更新 {}", target.title),
        });
    }

    let message = if issues.is_empty() {
        format!("已更新 {updated_count} 项外部资源")
    } else {
        format!("已更新 {updated_count} 项，{} 项失败", issues.len())
    };
    Ok(ResourceUpdate {
        list,
        issues,
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn spawn_mock_mihomo(responses: HashMap<String, (u16, String)>) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let count = responses.len().max(1);
        let handle = thread::spawn(move || {
            for _ in 0..count {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first = req.lines().next().unwrap_or("");
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let path = parts.next().unwrap_or("/");
                let key = format!("{method} {path}");
                let (status, body) = responses
                    .get(&key)
                    .or_else(|| responses.get(path))
                    .cloned()
                    .unwrap_or((404, "{}".into()));
                let resp = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn fetches_policy_groups_and_explains_domain_against_mock_mihomo() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.yaml");
        fs::write(
            &cfg,
            "proxy-groups:\n  - name: Proxy\n    type: select\n  - name: AI\n    type: select\nrules:\n  - DOMAIN-SUFFIX,openai.com,AI\n  - MATCH,Proxy\n",
        )
        .unwrap();

        let mut map = HashMap::new();
        map.insert(
            "GET /proxies".into(),
            (
                200,
                r#"{"proxies":{"Proxy":{"type":"Selector","now":"HK-01","all":["HK-01","JP-01"]},"AI":{"type":"Selector","now":"Proxy","all":["Proxy","US-01"]}}}"#
                    .into(),
            ),
        );
        map.insert(
            "GET /rules".into(),
            (
                200,
                r#"{"rules":[{"type":"DomainSuffix","payload":"openai.com","proxy":"AI"},{"type":"Match","payload":"","proxy":"Proxy"}]}"#
                    .into(),
            ),
        );

        let (api_url, handle) = spawn_mock_mihomo(map);
        let settings = MihomoSettings {
            api_url,
            secret: String::new(),
            config_dir: dir.path().to_string_lossy().into_owned(),
            config_file: "config.yaml".into(),
            prefer_mihomo: true,
            core_path: String::new(),
        };

        let explain = explain_domain_with(&settings, "https://api.openai.com/v1/chat").unwrap();
        handle.join().unwrap();
        assert_eq!(explain.policy_group, "AI");
        assert_eq!(explain.final_node, "HK-01");
    }

    #[test]
    fn ingests_connections_into_recent_snapshot() {
        let payload: MihomoConnectionsPayload = serde_json::from_str(
            r#"{
                "downloadTotal": 20480,
                "uploadTotal": 4096,
                "connections": [
                    {
                        "id": "conn-1",
                        "upload": 1024,
                        "download": 8192,
                        "start": "2026-12-23T18:30:00Z",
                        "chains": ["US-01", "AI"],
                        "rule": "DomainSuffix",
                        "rulePayload": "openai.com",
                        "metadata": {
                            "host": "api.openai.com",
                            "process": "Cursor.exe",
                            "processPath": "C:\\Program Files\\Cursor\\Cursor.exe"
                        }
                    }
                ]
            }"#,
        )
        .unwrap();

        let mut st = SessionTrafficState::default();
        st.seen_conns.insert(
            "conn-1".into(),
            ConnRecord {
                process: payload.connections.as_ref().unwrap()[0]
                    .metadata
                    .process_path
                    .clone(),
                host: "api.openai.com".into(),
                policy: "AI".into(),
                rule_type: "DomainSuffix".into(),
                rule_payload: "openai.com".into(),
                up: 1024,
                down: 8192,
                start_hhmm: "18:30".into(),
            },
        );
        let snap = build_recent_snapshot(&st);
        assert_eq!(snap.request_count, 1);
        assert_eq!(snap.groups.len(), 1);
        assert_eq!(snap.groups[0].hosts[0].host, "api.openai.com");
        assert_eq!(snap.groups[0].down_bytes, 8192);
    }
}
