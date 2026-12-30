//! Session-scoped traffic capture, real-browser URL launcher, eTLD+1 domain
//! aggregation, baseline noise suppression, and subscription exit resolution
//! shared across macOS (Surge) and Windows (mihomo).

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::process::Command;

use super::group_source::GroupSourceTarget;
use super::resources::ExternalResource;
use super::{
    OverrideRule, PolicyGroup, RuleType, SURGE_CLI_PATH, display_process_name, extract_host,
    has_surge_cli, mihomo, rule_process_value,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    Web,
    App,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserFilter {
    Auto,
    Chrome,
    Safari,
    Arc,
    Edge,
    Firefox,
    Brave,
    All,
}

impl BrowserFilter {
    pub fn options_for_platform() -> &'static [BrowserFilter] {
        #[cfg(target_os = "macos")]
        {
            &[
                BrowserFilter::Auto,
                BrowserFilter::Chrome,
                BrowserFilter::Safari,
                BrowserFilter::Arc,
                BrowserFilter::Edge,
                BrowserFilter::Firefox,
                BrowserFilter::Brave,
                BrowserFilter::All,
            ]
        }
        #[cfg(not(target_os = "macos"))]
        {
            &[
                BrowserFilter::Auto,
                BrowserFilter::Edge,
                BrowserFilter::Chrome,
                BrowserFilter::Firefox,
                BrowserFilter::Brave,
                BrowserFilter::All,
            ]
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BrowserFilter::Auto => "自动识别浏览器",
            BrowserFilter::Chrome => "Google Chrome",
            BrowserFilter::Safari => "Safari",
            BrowserFilter::Arc => "Arc",
            BrowserFilter::Edge => "Microsoft Edge",
            BrowserFilter::Firefox => "Firefox",
            BrowserFilter::Brave => "Brave",
            BrowserFilter::All => "全部进程（不过滤）",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            BrowserFilter::Auto => "浏览器: 自动",
            BrowserFilter::Chrome => "Chrome",
            BrowserFilter::Safari => "Safari",
            BrowserFilter::Arc => "Arc",
            BrowserFilter::Edge => "Edge",
            BrowserFilter::Firefox => "Firefox",
            BrowserFilter::Brave => "Brave",
            BrowserFilter::All => "全部进程",
        }
    }

    #[allow(dead_code)]
    pub fn next(self) -> Self {
        let list = Self::options_for_platform();
        let idx = list.iter().position(|&b| b == self).unwrap_or(0);
        list[(idx + 1) % list.len()]
    }

    pub fn matches_process(self, process_name: &str, process_path: &str, app_key: &str) -> bool {
        if self == BrowserFilter::All {
            return true;
        }
        let hay = format!(
            "{} {} {}",
            process_name.to_ascii_lowercase(),
            process_path.to_ascii_lowercase(),
            app_key.to_ascii_lowercase()
        );
        match self {
            BrowserFilter::All => true,
            BrowserFilter::Chrome => hay.contains("chrome") && !hay.contains("chromedriver"),
            BrowserFilter::Safari => {
                hay.contains("safari")
                    || hay.contains("webkit.networking")
                    || hay.contains("com.apple.webkit")
            }
            BrowserFilter::Arc => hay.contains("/arc.app") || hay.contains("arc helper") || process_name.eq_ignore_ascii_case("arc") || process_name.eq_ignore_ascii_case("arc.exe"),
            BrowserFilter::Edge => hay.contains("msedge") || hay.contains("microsoft edge"),
            BrowserFilter::Firefox => hay.contains("firefox"),
            BrowserFilter::Brave => hay.contains("brave"),
            BrowserFilter::Auto => {
                const TOKENS: &[&str] = &[
                    "chrome",
                    "safari",
                    "webkit.networking",
                    "com.apple.webkit",
                    "/arc.app",
                    "arc helper",
                    "msedge",
                    "microsoft edge",
                    "firefox",
                    "brave",
                    "opera",
                    "vivaldi",
                    "orion",
                    "zen browser",
                    "dia.app",
                    "comet.app",
                    "chromium",
                    "browser",
                ];
                TOKENS.iter().any(|t| hay.contains(t))
                    || process_name.eq_ignore_ascii_case("arc")
                    || process_name.eq_ignore_ascii_case("arc.exe")
                    || process_name.eq_ignore_ascii_case("zen")
                    || process_name.eq_ignore_ascii_case("zen.exe")
            }
        }
    }
}

/// Normalizes user URL input (adding `https://` when omitted) and verifies it uses `http` or `https`.
pub fn normalize_capture_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("网址不能为空".into());
    }
    if trimmed.chars().any(char::is_control) || trimmed.contains(char::is_whitespace) {
        return Err("网址包含无效空格或控制字符".into());
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = url::Url::parse(&with_scheme).map_err(|_| "请输入有效的 http/https 网址或域名")?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("仅支持打开 http 或 https 网址".into());
    }
    Ok(parsed.to_string())
}

/// Opens a validated HTTP(S) URL in the real user browser (preserving cookies/login state).
pub fn open_capture_url(raw: &str, browser: BrowserFilter) -> Result<String, String> {
    let url = normalize_capture_url(raw)?;

    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        let app_name = match browser {
            BrowserFilter::Chrome => Some("Google Chrome"),
            BrowserFilter::Safari => Some("Safari"),
            BrowserFilter::Arc => Some("Arc"),
            BrowserFilter::Edge => Some("Microsoft Edge"),
            BrowserFilter::Firefox => Some("Firefox"),
            BrowserFilter::Brave => Some("Brave Browser"),
            BrowserFilter::Auto | BrowserFilter::All => None,
        };
        if let Some(app) = app_name {
            cmd.args(["-a", app]);
        }
        cmd.arg(&url);
        let status = cmd.status().map_err(|e| format!("打开浏览器失败: {e}"))?;
        if status.success() {
            Ok(url)
        } else if app_name.is_some() {
            // Fallback to system default browser if the requested browser isn't installed.
            let fallback = Command::new("open")
                .arg(&url)
                .status()
                .map_err(|e| format!("打开默认浏览器失败: {e}"))?;
            if fallback.success() {
                Ok(url)
            } else {
                Err("无法在浏览器中打开该网址".into())
            }
        } else {
            Err("无法在浏览器中打开该网址".into())
        }
    }

    #[cfg(target_os = "windows")]
    {
        use std::process::Stdio;
        let exe = match browser {
            BrowserFilter::Chrome => Some("chrome.exe"),
            BrowserFilter::Edge => Some("msedge.exe"),
            BrowserFilter::Firefox => Some("firefox.exe"),
            BrowserFilter::Brave => Some("brave.exe"),
            _ => None,
        };
        if let Some(bin) = exe {
            if crate::platform::quiet_command(bin)
                .arg(&url)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .is_ok()
            {
                return Ok(url);
            }
        }
        crate::platform::quiet_command("explorer.exe")
            .arg(&url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("打开默认浏览器失败: {e}"))?;
        Ok(url)
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = browser;
        let status = Command::new("xdg-open")
            .arg(&url)
            .status()
            .map_err(|e| format!("打开浏览器失败: {e}"))?;
        if status.success() {
            Ok(url)
        } else {
            Err("无法在浏览器中打开该网址".into())
        }
    }
}

/// One raw request observed from either macOS Surge or Windows mihomo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CapturedRequest {
    pub id: String,
    pub numeric_id: u64,
    pub host: String,
    pub process_name: String,
    pub process_path: String,
    /// Stable per-app grouping key: `/Applications/Foo.app/` on macOS or normalized `.exe` / path on Windows.
    pub app_key: String,
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub rule: String,
    pub policy_group: String,
    pub final_node: String,
    pub failed: bool,
    pub start_unix_ms: u64,
}

impl CapturedRequest {
    pub fn total_bytes(&self) -> u64 {
        self.up_bytes.saturating_add(self.down_bytes)
    }

    pub fn display_process(&self) -> String {
        if !self.app_key.is_empty() {
            display_process_name(&self.app_key)
        } else if !self.process_name.is_empty() {
            display_process_name(&self.process_name)
        } else if !self.process_path.is_empty() {
            display_process_name(&self.process_path)
        } else {
            "未知进程".to_string()
        }
    }
}

#[derive(serde::Deserialize)]
struct SurgeDumpPayload {
    #[serde(default)]
    requests: Vec<SurgeRawRequest>,
}

#[derive(serde::Deserialize)]
struct SurgeRawRequest {
    #[serde(default)]
    id: u64,
    #[serde(rename = "remoteHost", default)]
    remote_host: String,
    #[serde(rename = "URL", default)]
    url: String,
    #[serde(rename = "processPath", default)]
    process_path: String,
    #[serde(rename = "pathForStatistics", default)]
    path_for_statistics: String,
    #[serde(rename = "inBytes", default)]
    in_bytes: u64,
    #[serde(rename = "outBytes", default)]
    out_bytes: u64,
    #[serde(default)]
    rule: String,
    #[serde(rename = "originalPolicyName", default)]
    original_policy_name: String,
    #[serde(rename = "policyName", default)]
    policy_name: String,
    #[serde(default)]
    failed: bool,
    #[serde(rename = "startDate", default)]
    start_date: f64,
}

pub fn extract_app_key(path_for_stats: &str, process_path: &str, process_name: &str) -> String {
    let stats = path_for_stats.trim();
    if !stats.is_empty() {
        return stats.to_string();
    }
    let pp = process_path.trim();
    if let Some(idx) = pp.to_ascii_lowercase().find(".app/") {
        return pp[..idx + 5].to_string();
    }
    if pp.to_ascii_lowercase().ends_with(".app") {
        return format!("{pp}/");
    }
    if !process_name.trim().is_empty() {
        return process_name.trim().to_string();
    }
    if !pp.is_empty() {
        return pp
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(pp)
            .to_string();
    }
    "未知进程".to_string()
}

fn clean_surge_host(remote_host: &str, raw_url: &str) -> String {
    let from_remote = extract_host(remote_host).to_ascii_lowercase();
    if !from_remote.is_empty() && from_remote.parse::<IpAddr>().is_err() {
        return from_remote;
    }
    let from_url = extract_host(raw_url).to_ascii_lowercase();
    if !from_url.is_empty() && from_url.parse::<IpAddr>().is_err() {
        return from_url;
    }
    String::new()
}

/// Normalizes a Surge rule descriptor like `RULE-SET ChinaMax.list` or `DOMAIN-SUFFIX github.com`
/// into a compact display label.
pub fn compact_rule_source(raw_rule: &str) -> String {
    let t = raw_rule.trim();
    if t.is_empty() {
        return "规则引擎".to_string();
    }
    let upper = t.to_ascii_uppercase();
    if upper == "FINAL" || upper.starts_with("FINAL ") || upper.starts_with("FINAL,")
        || upper == "MATCH" || upper.starts_with("MATCH,")
    {
        return "FINAL".to_string();
    }
    if let Some(rest) = t.strip_prefix("RULE-SET ").or_else(|| t.strip_prefix("RULE-SET,")) {
        let name = rest.split(',').next().unwrap_or(rest).trim();
        if !name.is_empty() {
            return name.to_string();
        }
    }
    if let Some(rest) = t.strip_prefix("GEOIP ").or_else(|| t.strip_prefix("GEOIP,")) {
        let code = rest.split(',').next().unwrap_or(rest).trim();
        if !code.is_empty() {
            return format!("GEOIP,{code}");
        }
    }
    t.to_string()
}

pub fn parse_surge_requests_json(json_str: &str) -> Result<Vec<CapturedRequest>, String> {
    let payload: SurgeDumpPayload =
        serde_json::from_str(json_str).map_err(|e| format!("解析 Surge 请求数据失败: {e}"))?;
    let mut out = Vec::with_capacity(payload.requests.len());
    for req in payload.requests {
        let host = clean_surge_host(&req.remote_host, &req.url);
        if host.is_empty() || host == "localhost" || host.ends_with(".local") {
            continue;
        }
        let process_name = req
            .process_path
            .rsplit(['/', '\\'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| req.path_for_statistics.trim())
            .to_string();
        let app_key = extract_app_key(&req.path_for_statistics, &req.process_path, &process_name);
        let policy_group = if !req.original_policy_name.trim().is_empty() {
            req.original_policy_name.trim().to_string()
        } else if !req.policy_name.trim().is_empty() {
            req.policy_name.trim().to_string()
        } else {
            "DIRECT".to_string()
        };
        let final_node = req.policy_name.trim().to_string();
        let start_unix_ms = if req.start_date > 0.0 {
            (req.start_date * 1000.0) as u64
        } else {
            0
        };
        out.push(CapturedRequest {
            id: req.id.to_string(),
            numeric_id: req.id,
            host,
            process_name,
            process_path: req.process_path,
            app_key,
            up_bytes: req.out_bytes,
            down_bytes: req.in_bytes,
            rule: compact_rule_source(&req.rule),
            policy_group,
            final_node,
            failed: req.failed,
            start_unix_ms,
        });
    }
    Ok(out)
}

/// Fetches live active + recent requests from the active backend (Surge CLI or mihomo API).
pub fn fetch_capture_requests() -> Result<Vec<CapturedRequest>, String> {
    if mihomo::is_mihomo_backend() {
        return mihomo::fetch_capture_requests();
    }
    if !has_surge_cli() {
        return Err("未检测到 surge-cli，请确认 Surge 已运行".into());
    }
    let mut merged: HashMap<String, CapturedRequest> = HashMap::new();
    let mut any_ok = false;

    for kind in ["recent", "active"] {
        let Ok(out) = Command::new(SURGE_CLI_PATH)
            .args(["dump", kind, "--raw"])
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        any_ok = true;
        let text = String::from_utf8_lossy(&out.stdout);
        if let Ok(list) = parse_surge_requests_json(&text) {
            for item in list {
                merge_one_request(&mut merged, item);
            }
        }
    }

    if !any_ok {
        return Err("无法从 Surge 读取实时请求，请确认 Surge 正在运行".into());
    }
    let mut vec: Vec<CapturedRequest> = merged.into_values().collect();
    vec.sort_by(|a, b| {
        b.numeric_id
            .cmp(&a.numeric_id)
            .then_with(|| b.start_unix_ms.cmp(&a.start_unix_ms))
    });
    Ok(vec)
}

pub fn merge_one_request(map: &mut HashMap<String, CapturedRequest>, incoming: CapturedRequest) {
    match map.get_mut(&incoming.id) {
        Some(existing) => {
            existing.up_bytes = existing.up_bytes.max(incoming.up_bytes);
            existing.down_bytes = existing.down_bytes.max(incoming.down_bytes);
            existing.failed = existing.failed || incoming.failed;
            if existing.rule.is_empty() && !incoming.rule.is_empty() {
                existing.rule = incoming.rule;
            }
            if existing.policy_group.is_empty() && !incoming.policy_group.is_empty() {
                existing.policy_group = incoming.policy_group;
            }
            if existing.final_node.is_empty() && !incoming.final_node.is_empty() {
                existing.final_node = incoming.final_node;
            }
        }
        None => {
            map.insert(incoming.id.clone(), incoming);
        }
    }
}

// ============================================================================
// eTLD+1 Root Domain Extraction & 3-Tier Relevance Classification
// ============================================================================

const MULTI_PART_TLDS: &[&str] = &[
    "co.uk", "org.uk", "ac.uk", "gov.uk",
    "com.cn", "net.cn", "org.cn", "gov.cn", "edu.cn", "ac.cn",
    "com.hk", "org.hk", "edu.hk", "gov.hk",
    "com.tw", "org.tw", "edu.tw", "gov.tw", "idv.tw",
    "co.jp", "ne.jp", "or.jp", "go.jp", "ac.jp",
    "com.au", "net.au", "org.au", "edu.au", "gov.au",
    "co.kr", "or.kr", "go.kr", "ne.kr",
    "com.sg", "org.sg", "edu.sg",
    "com.br", "org.br", "net.br",
    "co.in", "org.in", "net.in",
    "co.nz", "org.nz", "net.nz",
    "com.mx", "com.my", "com.vn", "co.id", "co.th", "com.tr", "com.ar", "com.ua", "co.za",
];

pub fn extract_root_domain(host: &str) -> String {
    let clean = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if clean.is_empty() || clean.parse::<IpAddr>().is_ok() {
        return clean;
    }
    let parts: Vec<&str> = clean.split('.').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 2 {
        return clean;
    }
    let last_two = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]);
    if MULTI_PART_TLDS.contains(&last_two.as_str()) && parts.len() >= 3 {
        format!("{}.{}", parts[parts.len() - 3], last_two)
    } else {
        last_two
    }
}

fn shared_third_party_warning(root: &str) -> Option<&'static str> {
    match root {
        "cloudfront.net" | "akamaihd.net" | "akamaiedge.net" | "akamai.net" | "fastly.net"
        | "edgekey.net" | "edgesuite.net" | "azureedge.net" | "cloudflare.net" | "cdn77.org"
        | "b-cdn.net" | "hwcdn.net" => {
            Some("通用 CDN，整后缀分流可能影响其他网站，建议展开仅勾选具体子域")
        }
        "amazonaws.com" | "googleapis.com" | "gstatic.com" | "googleusercontent.com"
        | "azurewebsites.net" | "windows.net" | "aliyuncs.com" | "alicdn.com" | "qcloud.com"
        | "myqcloud.com" | "byteimg.com" | "volces.com" | "r2.dev" | "workers.dev"
        | "pages.dev" | "vercel.app" | "netlify.app" | "herokuapp.com" | "appspot.com"
        | "firebaseapp.com" | "firebaseio.com" | "github.io" => {
            Some("共享云托管 / 公共平台域名，建议展开仅勾选目标专属子域")
        }
        "jsdelivr.net" | "unpkg.com" | "cdnjs.cloudflare.com" | "typekit.net" | "fontawesome.com" => {
            Some("公共静态资源 / 字体库，整后缀可能影响其他网站")
        }
        "stripe.com" | "paypal.com" | "auth0.com" | "okta.com" | "recaptcha.net" | "hcaptcha.com"
        | "cloudflare.com" | "challenges.cloudflare.com" => {
            Some("通用鉴权 / 支付 / 防护服务，建议按需勾选")
        }
        _ => None,
    }
}

fn noise_domain_reason(root: &str) -> Option<&'static str> {
    match root {
        "sentry.io" | "bugsnag.com" | "datadoghq.com" | "newrelic.com" | "rollbar.com"
        | "raygun.io" | "crashlytics.com" => Some("错误上报 / 遥测"),
        "googletagmanager.com" | "google-analytics.com" | "doubleclick.net"
        | "googlesyndication.com" | "googleadservices.com" | "hotjar.com" | "mixpanel.com"
        | "segment.io" | "segment.com" | "amplitude.com" | "clarity.ms" | "intercom.io"
        | "fullstory.com" | "posthog.com" | "umeng.com" | "cnzz.com" | "sensorsdata.cn"
        | "growingio.com" | "ads-twitter.com" | "adnxs.com" | "criteo.com" | "taboola.com"
        | "outbrain.com" | "scorecardresearch.com" => Some("埋点统计 / 广告"),
        "icloud.com" | "icloud.com.cn" | "apple.com" | "mzstatic.com" | "aaplimg.com"
        | "windowsupdate.com" | "msftconnecttest.com" | "msftncsi.com" | "trafficmanager.net"
        | "digicert.com" | "ocsp.pki.goog" | "lencr.org" | "sectigo.com" => {
            Some("系统后台 / 证书校验")
        }
        _ => None,
    }
}

/// Checks if `root` is strongly related to `target_root` (exact match, shared brand stem, or known sibling suite).
pub fn is_related_to_target(root: &str, target_root: &str) -> bool {
    if root.is_empty() || target_root.is_empty() {
        return false;
    }
    if root == target_root {
        return true;
    }
    fn stem(d: &str) -> &str {
        d.split('.').next().unwrap_or("")
    }
    let rs = stem(root);
    let ts = stem(target_root);
    if ts.len() >= 4 && rs.len() >= 4 && (rs.starts_with(ts) || ts.starts_with(rs)) {
        return true;
    }
    const RELATED_SUITES: &[&[&str]] = &[
        &["youtube.com", "ytimg.com", "googlevideo.com", "ggpht.com", "youtu.be"],
        &["github.com", "githubusercontent.com", "githubassets.com", "github.dev"],
        &["openai.com", "chatgpt.com", "oaistatic.com", "oaiusercontent.com"],
        &["claude.ai", "anthropic.com", "claude.com", "claudeusercontent.com"],
        &["discord.com", "discord.gg", "discordapp.com", "discordapp.net", "discord.media"],
        &["x.com", "twitter.com", "twimg.com", "t.co"],
        &["steampowered.com", "steamcommunity.com", "steamstatic.com", "steamcontent.com"],
        &["figma.com", "figmausercontent.com", "figmacdn.com"],
        &["notion.so", "notion.site", "notion-static.com"],
        &["spotify.com", "scdn.co", "spotifycdn.com"],
        &["netflix.com", "nflxvideo.net", "nflximg.net", "nflxso.net", "nflxext.com"],
        &["twitch.tv", "ttvnw.net", "jtvnw.net"],
        &["reddit.com", "redd.it", "redditstatic.com", "redditmedia.com"],
        &["telegram.org", "t.me", "telegram.me", "tdesktop.com"],
    ];
    RELATED_SUITES
        .iter()
        .any(|suite| suite.contains(&target_root) && suite.contains(&root))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DomainTier {
    Core,
    ThirdParty,
    Noise,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainMatchKind {
    Suffix,
    Exact,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummarizedSubdomain {
    pub host: String,
    pub hits: usize,
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub route_group: String,
    pub route_source: String,
    pub final_node: String,
    pub failed_hits: usize,
    pub checked: bool,
}

impl SummarizedSubdomain {
    pub fn total_bytes(&self) -> u64 {
        self.up_bytes.saturating_add(self.down_bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummarizedDomainGroup {
    pub root: String,
    pub tier: DomainTier,
    pub warning: Option<String>,
    pub noise_tag: Option<String>,
    pub hits: usize,
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub route_group: String,
    pub route_source: String,
    pub final_node: String,
    pub failed_hits: usize,
    pub existing_override: Option<String>,
    pub checked: bool,
    pub expanded: bool,
    pub match_kind: DomainMatchKind,
    pub newly_appended: bool,
    pub subdomains: Vec<SummarizedSubdomain>,
}

impl SummarizedDomainGroup {
    pub fn total_bytes(&self) -> u64 {
        self.up_bytes.saturating_add(self.down_bytes)
    }

    pub fn checked_subdomain_count(&self) -> usize {
        self.subdomains.iter().filter(|s| s.checked).count()
    }

    pub fn is_selected(&self) -> bool {
        self.checked || self.subdomains.iter().any(|s| s.checked)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedAppSummary {
    pub app_key: String,
    pub display_name: String,
    pub rule_value_default: String,
    pub exe_name: String,
    pub full_path: String,
    pub helper_count: usize,
    pub total_hits: usize,
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub existing_override: Option<String>,
    pub domains: Vec<SummarizedDomainGroup>,
}

impl CapturedAppSummary {
    pub fn total_bytes(&self) -> u64 {
        self.up_bytes.saturating_add(self.down_bytes)
    }
}

#[derive(Clone, Debug, Default)]
pub struct CaptureSummary {
    pub total_requests: usize,
    pub filtered_noise_roots: usize,
    pub web_domains: Vec<SummarizedDomainGroup>,
    pub apps: Vec<CapturedAppSummary>,
}

fn find_override_for_host(rules: &[OverrideRule], host: &str) -> Option<String> {
    let needle = host.trim().to_ascii_lowercase();
    rules.iter().find_map(|r| {
        if !r.enabled || r.rule_type.is_app() {
            return None;
        }
        let rv = r.value.trim().trim_matches('"').to_ascii_lowercase();
        let hit = match r.rule_type {
            RuleType::Domain => needle == rv,
            RuleType::DomainSuffix => needle == rv || needle.ends_with(&format!(".{rv}")),
            RuleType::DomainKeyword => !rv.is_empty() && needle.contains(&rv),
            RuleType::ProcessName => false,
        };
        hit.then(|| r.group.clone())
    })
}

fn find_override_for_app(
    rules: &[OverrideRule],
    app_key: &str,
    exe_name: &str,
    full_path: &str,
) -> Option<String> {
    let candidates: Vec<String> = [app_key, exe_name, full_path]
        .into_iter()
        .map(|s| s.trim().trim_end_matches('/').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    rules.iter().find_map(|r| {
        if !r.enabled || !r.rule_type.is_app() {
            return None;
        }
        let rv = r
            .value
            .trim()
            .trim_matches('"')
            .trim_end_matches('/')
            .to_ascii_lowercase();
        candidates
            .iter()
            .any(|c| c == &rv || (!rv.is_empty() && c.starts_with(&format!("{rv}/"))))
            .then(|| r.group.clone())
    })
}

fn build_domain_groups(
    requests: &[&CapturedRequest],
    baseline_roots: &HashSet<String>,
    target_root: Option<&str>,
    existing_rules: &[OverrideRule],
    prev_state: Option<&HashMap<String, (bool, bool, DomainMatchKind, HashSet<String>)>>,
) -> (Vec<SummarizedDomainGroup>, usize) {
    struct HostAcc {
        hits: usize,
        up: u64,
        down: u64,
        failed: usize,
        route_group: String,
        route_source: String,
        final_node: String,
    }

    let mut by_root: HashMap<String, HashMap<String, HostAcc>> = HashMap::new();
    for req in requests {
        if req.host.is_empty() {
            continue;
        }
        let root = extract_root_domain(&req.host);
        if root.is_empty() {
            continue;
        }
        let entry = by_root
            .entry(root)
            .or_default()
            .entry(req.host.clone())
            .or_insert_with(|| HostAcc {
                hits: 0,
                up: 0,
                down: 0,
                failed: 0,
                route_group: req.policy_group.clone(),
                route_source: req.rule.clone(),
                final_node: req.final_node.clone(),
            });
        entry.hits += 1;
        entry.up = entry.up.saturating_add(req.up_bytes);
        entry.down = entry.down.saturating_add(req.down_bytes);
        if req.failed {
            entry.failed += 1;
        }
        if entry.route_group.is_empty() && !req.policy_group.is_empty() {
            entry.route_group = req.policy_group.clone();
        }
        if entry.route_source.is_empty() && !req.rule.is_empty() {
            entry.route_source = req.rule.clone();
        }
        if entry.final_node.is_empty() && !req.final_node.is_empty() {
            entry.final_node = req.final_node.clone();
        }
    }

    let mut groups = Vec::with_capacity(by_root.len());
    let mut noise_count = 0usize;

    for (root, host_map) in by_root {
        let mut total_hits = 0usize;
        let mut total_up = 0u64;
        let mut total_down = 0u64;
        let mut total_failed = 0usize;
        let mut primary_group = String::new();
        let mut primary_source = String::new();
        let mut primary_node = String::new();
        let mut top_hits = 0usize;

        let mut subs: Vec<SummarizedSubdomain> = host_map
            .into_iter()
            .map(|(host, acc)| {
                total_hits += acc.hits;
                total_up = total_up.saturating_add(acc.up);
                total_down = total_down.saturating_add(acc.down);
                total_failed += acc.failed;
                if acc.hits >= top_hits {
                    top_hits = acc.hits;
                    primary_group = acc.route_group.clone();
                    primary_source = acc.route_source.clone();
                    primary_node = acc.final_node.clone();
                }
                SummarizedSubdomain {
                    host,
                    hits: acc.hits,
                    up_bytes: acc.up,
                    down_bytes: acc.down,
                    route_group: acc.route_group,
                    route_source: acc.route_source,
                    final_node: acc.final_node,
                    failed_hits: acc.failed,
                    checked: false,
                }
            })
            .collect();

        subs.sort_by(|a, b| {
            b.total_bytes()
                .cmp(&a.total_bytes())
                .then_with(|| b.hits.cmp(&a.hits))
                .then_with(|| a.host.cmp(&b.host))
        });

        let related = target_root.is_some_and(|t| is_related_to_target(&root, t));
        let shared_warn = shared_third_party_warning(&root);
        let noise_reason = noise_domain_reason(&root);
        let in_baseline = baseline_roots.contains(&root);

        let (tier, warning, noise_tag) = if related {
            (DomainTier::Core, None, None)
        } else if let Some(reason) = noise_reason {
            noise_count += 1;
            (DomainTier::Noise, None, Some(reason.to_string()))
        } else if in_baseline {
            noise_count += 1;
            (
                DomainTier::Noise,
                None,
                Some("后台基线自动过滤".to_string()),
            )
        } else if let Some(warn) = shared_warn {
            (DomainTier::ThirdParty, Some(warn.to_string()), None)
        } else {
            (DomainTier::Core, None, None)
        };

        let existing_override = find_override_for_host(existing_rules, &root);

        let (checked, expanded, match_kind, newly_appended) = if let Some(prev) = prev_state {
            if let Some((was_checked, was_expanded, prev_kind, checked_hosts)) = prev.get(&root) {
                for s in &mut subs {
                    s.checked = *was_checked || checked_hosts.contains(&s.host);
                }
                (*was_checked, *was_expanded, *prev_kind, false)
            } else {
                let default_checked = tier == DomainTier::Core && existing_override.is_none();
                if default_checked {
                    for s in &mut subs {
                        s.checked = true;
                    }
                }
                (default_checked, false, DomainMatchKind::Suffix, true)
            }
        } else {
            let default_checked = tier == DomainTier::Core && existing_override.is_none();
            if default_checked {
                for s in &mut subs {
                    s.checked = true;
                }
            }
            (default_checked, false, DomainMatchKind::Suffix, false)
        };

        groups.push(SummarizedDomainGroup {
            root,
            tier,
            warning,
            noise_tag,
            hits: total_hits,
            up_bytes: total_up,
            down_bytes: total_down,
            route_group: primary_group,
            route_source: primary_source,
            final_node: primary_node,
            failed_hits: total_failed,
            existing_override,
            checked,
            expanded,
            match_kind,
            newly_appended,
            subdomains: subs,
        });
    }

    groups.sort_by(|a, b| {
        let rank = |t: DomainTier| match t {
            DomainTier::Core => 0u8,
            DomainTier::ThirdParty => 1u8,
            DomainTier::Noise => 2u8,
        };
        let rel = |g: &SummarizedDomainGroup| {
            target_root.is_some_and(|t| is_related_to_target(&g.root, t))
        };
        rank(a.tier)
            .cmp(&rank(b.tier))
            .then_with(|| rel(b).cmp(&rel(a)))
            .then_with(|| b.hits.cmp(&a.hits))
            .then_with(|| b.total_bytes().cmp(&a.total_bytes()))
            .then_with(|| a.root.cmp(&b.root))
    });

    (groups, noise_count)
}

/// Summarizes captured requests into both web domain tiers and per-app breakdowns.
pub fn summarize_capture(
    requests: &[CapturedRequest],
    baseline_roots: &HashSet<String>,
    mode: CaptureMode,
    target_url: &str,
    browser_filter: BrowserFilter,
    target_app_key: Option<&str>,
    existing_rules: &[OverrideRule],
    prev_web_domains: Option<&[SummarizedDomainGroup]>,
) -> CaptureSummary {
    let target_host = extract_host(target_url).to_ascii_lowercase();
    let target_root = if target_host.is_empty() {
        None
    } else {
        Some(extract_root_domain(&target_host))
    };

    let prev_map: Option<HashMap<String, (bool, bool, DomainMatchKind, HashSet<String>)>> =
        prev_web_domains.map(|list| {
            list.iter()
                .map(|g| {
                    let sub_set: HashSet<String> = g
                        .subdomains
                        .iter()
                        .filter(|s| s.checked)
                        .map(|s| s.host.clone())
                        .collect();
                    (
                        g.root.clone(),
                        (g.checked, g.expanded, g.match_kind, sub_set),
                    )
                })
                .collect()
        });

    // Web filtered requests
    let web_reqs: Vec<&CapturedRequest> = requests
        .iter()
        .filter(|r| {
            mode != CaptureMode::Web
                || browser_filter.matches_process(&r.process_name, &r.process_path, &r.app_key)
        })
        .collect();
    // If browser filter matched nothing in Web mode, gracefully fall back to all requests so user still sees traffic.
    let effective_web_reqs: Vec<&CapturedRequest> = if web_reqs.is_empty() && !requests.is_empty() {
        requests.iter().collect()
    } else {
        web_reqs
    };

    let (web_domains, filtered_noise_roots) = build_domain_groups(
        &effective_web_reqs,
        baseline_roots,
        target_root.as_deref(),
        existing_rules,
        prev_map.as_ref(),
    );

    // Per-App aggregation (merges Helper/child processes under the same app_key)
    let mut by_app: HashMap<String, Vec<&CapturedRequest>> = HashMap::new();
    for r in requests {
        if let Some(filter_key) = target_app_key {
            let fk = filter_key.trim().trim_end_matches('/').to_ascii_lowercase();
            let ak = r.app_key.trim().trim_end_matches('/').to_ascii_lowercase();
            let pn = r.process_name.to_ascii_lowercase();
            let pp = r.process_path.to_ascii_lowercase();
            if !fk.is_empty() && ak != fk && pn != fk && !pp.contains(&fk) {
                continue;
            }
        }
        by_app.entry(r.app_key.clone()).or_default().push(r);
    }

    let mut apps: Vec<CapturedAppSummary> = by_app
        .into_iter()
        .map(|(app_key, app_reqs)| {
            let mut total_hits = 0usize;
            let mut up_bytes = 0u64;
            let mut down_bytes = 0u64;
            let mut distinct_procs: HashSet<String> = HashSet::new();
            let mut exe_name = String::new();
            let mut full_path = String::new();

            for r in &app_reqs {
                total_hits += 1;
                up_bytes = up_bytes.saturating_add(r.up_bytes);
                down_bytes = down_bytes.saturating_add(r.down_bytes);
                if !r.process_name.is_empty() {
                    distinct_procs.insert(r.process_name.to_ascii_lowercase());
                    if exe_name.is_empty()
                        || (!r.process_name.to_ascii_lowercase().contains("helper")
                            && exe_name.to_ascii_lowercase().contains("helper"))
                    {
                        exe_name = r.process_name.clone();
                    }
                }
                if !r.process_path.is_empty()
                    && (full_path.is_empty()
                        || (!r.process_path.to_ascii_lowercase().contains("helper")
                            && full_path.to_ascii_lowercase().contains("helper")))
                {
                    full_path = r.process_path.clone();
                }
            }
            let display_name = display_process_name(&app_key);
            if exe_name.is_empty() {
                exe_name = display_name.clone();
            }
            let rule_value_default = rule_process_value(&app_key);
            let helper_count = distinct_procs.len().saturating_sub(1);
            let existing_override =
                find_override_for_app(existing_rules, &app_key, &exe_name, &full_path);

            let (domains, _) =
                build_domain_groups(&app_reqs, baseline_roots, None, existing_rules, None);

            CapturedAppSummary {
                app_key,
                display_name,
                rule_value_default,
                exe_name,
                full_path,
                helper_count,
                total_hits,
                up_bytes,
                down_bytes,
                existing_override,
                domains,
            }
        })
        .collect();

    apps.sort_by(|a, b| {
        b.total_hits
            .cmp(&a.total_hits)
            .then_with(|| b.total_bytes().cmp(&a.total_bytes()))
            .then_with(|| a.display_name.cmp(&b.display_name))
    });

    CaptureSummary {
        total_requests: match mode {
            CaptureMode::Web => effective_web_reqs.len(),
            CaptureMode::App => apps.iter().map(|a| a.total_hits).sum(),
        },
        filtered_noise_roots,
        web_domains,
        apps,
    }
}

// ============================================================================
// Option A: Subscription Exit Options (Reuse Existing Group or Auto-Create)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubscriptionExitOption {
    pub resource_id: String,
    pub title: String,
    pub source_display: String,
    pub group_target: GroupSourceTarget,
    /// Mihomo `proxy-providers` key (when on mihomo backend).
    pub mihomo_provider_name: Option<String>,
    /// Existing `select` policy group bound to this subscription, if any.
    pub existing_group: Option<String>,
    /// Clean suggested group name if auto-creating a new `select` policy group.
    pub suggested_group_name: String,
    pub node_count: usize,
    pub default_node: String,
    pub nodes: Vec<String>,
}

fn sanitize_group_name(raw: &str, fallback_idx: usize) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|&c| !matches!(c, '=' | ',' | '[' | ']' | '#' | ':' | '\r' | '\n' | '"'))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        format!("订阅专线-{}", fallback_idx + 1)
    } else {
        trimmed.chars().take(28).collect()
    }
}

fn is_select_policy_group(g: &PolicyGroup) -> bool {
    let k = g.kind.to_ascii_lowercase();
    k.contains("select") || g.kind.contains("手动选择")
}

/// Builds the list of selectable subscription exits for the Traffic Capture bottom dock.
pub fn build_subscription_exit_options(
    resources: &[ExternalResource],
    groups: &[PolicyGroup],
    privacy_mode: bool,
) -> Vec<SubscriptionExitOption> {
    let existing_names: HashSet<String> = groups
        .iter()
        .map(|g| g.id.to_ascii_lowercase())
        .collect();
    let include_proxy_count = resources
        .iter()
        .filter(|r| {
            r.is_proxy_source()
                && r.source_kind == super::resources::ResourceSourceKind::Include
        })
        .count();
    let mut out = Vec::new();
    let mut seen_sources = HashSet::new();

    for (idx, r) in resources.iter().filter(|r| r.is_proxy_source()).enumerate() {
        let src = r.raw_source.trim();
        if src.is_empty() || !seen_sources.insert(src.to_string()) {
            continue;
        }
        // Check if an existing `select` policy group is already bound exclusively to this subscription.
        // When multiple `#!include` proxy subscriptions exist, `include-all-proxies` groups aggregate
        // all of them, so prefer creating a dedicated `policy-path` group for each individual subscription.
        let can_reuse_bound = r.source_kind != super::resources::ResourceSourceKind::Include
            || include_proxy_count <= 1;
        let existing_group = if can_reuse_bound {
            r.bound_policies.iter().find_map(|bp| {
                groups
                    .iter()
                    .find(|g| g.id == *bp && is_select_policy_group(g))
                    .map(|g| g.id.clone())
            })
        } else {
            None
        };

        let (default_node, nodes) = if let Some(ref eg) = existing_group {
            if let Some(g) = groups.iter().find(|x| x.id == *eg) {
                let def = if !g.selected_node.is_empty() {
                    g.selected_node.clone()
                } else {
                    g.options.first().cloned().unwrap_or_else(|| "默认节点".into())
                };
                let opts = if !g.options.is_empty() {
                    g.options.clone()
                } else {
                    r.nodes.iter().map(|n| n.name.clone()).collect()
                };
                (def, opts)
            } else {
                let opts: Vec<String> = r.nodes.iter().map(|n| n.name.clone()).collect();
                let def = opts.first().cloned().unwrap_or_else(|| "默认节点".into());
                (def, opts)
            }
        } else {
            let opts: Vec<String> = r.nodes.iter().map(|n| n.name.clone()).collect();
            let def = opts.first().cloned().unwrap_or_else(|| "订阅默认节点".into());
            (def, opts)
        };

        let mut suggested = sanitize_group_name(&r.title, idx);
        if existing_group.is_none() && existing_names.contains(&suggested.to_ascii_lowercase()) {
            suggested = format!("{suggested}-专线");
        }

        // In mihomo, `ExternalResource.cli_key` holds the `proxy-providers` name (`r.id` is `provider:<name>`).
        let mihomo_provider_name = r
            .cli_key
            .clone()
            .or_else(|| r.id.strip_prefix("provider:").map(str::to_string));

        let node_count = r.item_count.unwrap_or(nodes.len());

        out.push(SubscriptionExitOption {
            resource_id: r.id.clone(),
            title: if r.title.trim().is_empty() {
                suggested.clone()
            } else {
                r.title.clone()
            },
            source_display: r.display_source(privacy_mode),
            group_target: GroupSourceTarget::PolicyPath(src.to_string()),
            mihomo_provider_name,
            existing_group,
            suggested_group_name: suggested,
            node_count,
            default_node,
            nodes,
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surge::resources::{ProxyNodePreview, ResourceCategory, ResourceSourceKind, ResourceSyncState};

    #[test]
    fn extracts_root_domains_with_multipart_tlds() {
        assert_eq!(extract_root_domain("api.figma.com"), "figma.com");
        assert_eq!(extract_root_domain("s3-alpha.figmausercontent.com"), "figmausercontent.com");
        assert_eq!(extract_root_domain("news.bbc.co.uk"), "bbc.co.uk");
        assert_eq!(extract_root_domain("static.feishu.com.cn"), "feishu.com.cn");
        assert_eq!(extract_root_domain("d2u3.cloudfront.net"), "cloudfront.net");
        assert_eq!(extract_root_domain("1.1.1.1"), "1.1.1.1");
    }

    #[test]
    fn parses_surge_raw_json_and_extracts_app_bundle() {
        let raw = r#"{
          "requests": [
            {
              "id": 1001,
              "remoteHost": "api.figma.com:443",
              "URL": "https://api.figma.com/v1/files",
              "processPath": "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper",
              "pathForStatistics": "/Applications/Google Chrome.app/",
              "inBytes": 4096,
              "outBytes": 512,
              "rule": "RULE-SET ChinaMax.list",
              "originalPolicyName": "DIRECT",
              "policyName": "DIRECT",
              "failed": false,
              "startDate": 1767074400.5
            },
            {
              "id": 1002,
              "remoteHost": "127.0.0.1:8080",
              "URL": "http://localhost:8080/health",
              "processPath": "/usr/bin/curl",
              "pathForStatistics": "/usr/bin/curl",
              "inBytes": 100,
              "outBytes": 50,
              "rule": "FINAL",
              "originalPolicyName": "DIRECT",
              "policyName": "DIRECT",
              "failed": false,
              "startDate": 1767074401.0
            }
          ]
        }"#;
        let list = parse_surge_requests_json(raw).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].host, "api.figma.com");
        assert_eq!(list[0].app_key, "/Applications/Google Chrome.app/");
        assert_eq!(list[0].rule, "ChinaMax.list");
        assert_eq!(list[0].policy_group, "DIRECT");
        assert_eq!(list[0].total_bytes(), 4608);
    }

    #[test]
    fn summarizes_web_capture_with_three_tiers_and_baseline_filtering() {
        let reqs = vec![
            CapturedRequest {
                id: "1".into(),
                numeric_id: 1,
                host: "www.figma.com".into(),
                process_name: "Google Chrome Helper".into(),
                process_path: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome Helper".into(),
                app_key: "/Applications/Google Chrome.app/".into(),
                up_bytes: 500,
                down_bytes: 10000,
                rule: "ChinaMax.list".into(),
                policy_group: "DIRECT".into(),
                final_node: "DIRECT".into(),
                failed: false,
                start_unix_ms: 1000,
            },
            CapturedRequest {
                id: "2".into(),
                numeric_id: 2,
                host: "s3.figmausercontent.com".into(),
                process_name: "Google Chrome".into(),
                process_path: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into(),
                app_key: "/Applications/Google Chrome.app/".into(),
                up_bytes: 200,
                down_bytes: 50000,
                rule: "FINAL".into(),
                policy_group: "Proxy".into(),
                final_node: "HK-01".into(),
                failed: false,
                start_unix_ms: 1100,
            },
            CapturedRequest {
                id: "3".into(),
                numeric_id: 3,
                host: "d123.cloudfront.net".into(),
                process_name: "Google Chrome".into(),
                process_path: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into(),
                app_key: "/Applications/Google Chrome.app/".into(),
                up_bytes: 100,
                down_bytes: 8000,
                rule: "GEOIP,CN".into(),
                policy_group: "DIRECT".into(),
                final_node: "DIRECT".into(),
                failed: false,
                start_unix_ms: 1200,
            },
            CapturedRequest {
                id: "4".into(),
                numeric_id: 4,
                host: "o123.ingest.sentry.io".into(),
                process_name: "Google Chrome".into(),
                process_path: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into(),
                app_key: "/Applications/Google Chrome.app/".into(),
                up_bytes: 100,
                down_bytes: 200,
                rule: "FINAL".into(),
                policy_group: "Proxy".into(),
                final_node: "HK-01".into(),
                failed: false,
                start_unix_ms: 1300,
            },
            CapturedRequest {
                id: "5".into(),
                numeric_id: 5,
                host: "mail-poll.background.net".into(),
                process_name: "Google Chrome".into(),
                process_path: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into(),
                app_key: "/Applications/Google Chrome.app/".into(),
                up_bytes: 50,
                down_bytes: 50,
                rule: "FINAL".into(),
                policy_group: "Proxy".into(),
                final_node: "HK-01".into(),
                failed: false,
                start_unix_ms: 1400,
            },
        ];

        let mut baseline = HashSet::new();
        baseline.insert("background.net".to_string());

        let summary = summarize_capture(
            &reqs,
            &baseline,
            CaptureMode::Web,
            "https://www.figma.com/design",
            BrowserFilter::Auto,
            None,
            &[],
            None,
        );

        let figma = summary.web_domains.iter().find(|d| d.root == "figma.com").unwrap();
        assert_eq!(figma.tier, DomainTier::Core);
        assert!(figma.checked);

        let figma_cdn = summary
            .web_domains
            .iter()
            .find(|d| d.root == "figmausercontent.com")
            .unwrap();
        assert_eq!(figma_cdn.tier, DomainTier::Core);
        assert!(figma_cdn.checked);

        let cf = summary
            .web_domains
            .iter()
            .find(|d| d.root == "cloudfront.net")
            .unwrap();
        assert_eq!(cf.tier, DomainTier::ThirdParty);
        assert!(!cf.checked);
        assert!(cf.warning.is_some());

        let sentry = summary.web_domains.iter().find(|d| d.root == "sentry.io").unwrap();
        assert_eq!(sentry.tier, DomainTier::Noise);
        assert!(!sentry.checked);

        let bg = summary
            .web_domains
            .iter()
            .find(|d| d.root == "background.net")
            .unwrap();
        assert_eq!(bg.tier, DomainTier::Noise);
        assert_eq!(bg.noise_tag.as_deref(), Some("后台基线自动过滤"));
        assert_eq!(summary.filtered_noise_roots, 2);
    }

    #[test]
    fn merges_helper_subprocesses_under_single_app_summary() {
        let reqs = vec![
            CapturedRequest {
                id: "1".into(),
                numeric_id: 1,
                host: "api2.cursor.sh".into(),
                process_name: "Cursor".into(),
                process_path: "/Applications/Cursor.app/Contents/MacOS/Cursor".into(),
                app_key: "/Applications/Cursor.app/".into(),
                up_bytes: 1000,
                down_bytes: 2000,
                rule: "FINAL".into(),
                policy_group: "Proxy".into(),
                final_node: "HK-01".into(),
                failed: false,
                start_unix_ms: 100,
            },
            CapturedRequest {
                id: "2".into(),
                numeric_id: 2,
                host: "api.cursor.com".into(),
                process_name: "Cursor Helper (Renderer)".into(),
                process_path: "/Applications/Cursor.app/Contents/Frameworks/Cursor Helper.app/Contents/MacOS/Cursor Helper".into(),
                app_key: "/Applications/Cursor.app/".into(),
                up_bytes: 500,
                down_bytes: 1500,
                rule: "ChinaMax.list".into(),
                policy_group: "DIRECT".into(),
                final_node: "DIRECT".into(),
                failed: false,
                start_unix_ms: 200,
            },
        ];

        let summary = summarize_capture(
            &reqs,
            &HashSet::new(),
            CaptureMode::App,
            "",
            BrowserFilter::All,
            None,
            &[],
            None,
        );
        assert_eq!(summary.apps.len(), 1);
        assert_eq!(summary.apps[0].display_name, "Cursor");
        assert_eq!(summary.apps[0].helper_count, 1);
        assert_eq!(summary.apps[0].total_hits, 2);
        assert_eq!(summary.apps[0].domains.len(), 2);
    }

    #[test]
    fn builds_subscription_exit_options_reusing_existing_select_group() {
        let groups = vec![
            PolicyGroup {
                id: "机场A".into(),
                label: "机场A".into(),
                kind: "手动选择".into(),
                selected_node: "JP-01".into(),
                options: vec!["JP-01".into(), "HK-01".into()],
            },
            PolicyGroup {
                id: "AutoTest".into(),
                label: "AutoTest".into(),
                kind: "url-test".into(),
                selected_node: "SG-01".into(),
                options: vec!["SG-01".into()],
            },
        ];
        let resources = vec![
            ExternalResource {
                id: "sub1".into(),
                cli_key: Some("AirportA".into()),
                category: ResourceCategory::ProxySource,
                source_kind: ResourceSourceKind::PolicyPath,
                type_badge: "订阅".into(),
                kind_subtitle: String::new(),
                is_local: false,
                title: "机场A".into(),
                raw_source: "https://a.example.com/sub".into(),
                url_masked: "https://a.example.com/***".into(),
                local_file_path: None,
                sync_state: ResourceSyncState::Ready,
                updated_at_ts: None,
                updated_at_full: String::new(),
                bound_policies: vec!["机场A".into()],
                rule_flags: String::new(),
                rule_order: None,
                item_count: Some(2),
                file_size_bytes: None,
                hit_count: 0,
                nodes: vec![],
                from_module: None,
            },
            ExternalResource {
                id: "sub2".into(),
                cli_key: Some("AirportB".into()),
                category: ResourceCategory::ProxySource,
                source_kind: ResourceSourceKind::Include,
                type_badge: "订阅".into(),
                kind_subtitle: String::new(),
                is_local: false,
                title: "机场B".into(),
                raw_source: "https://b.example.com/sub".into(),
                url_masked: "https://b.example.com/***".into(),
                local_file_path: None,
                sync_state: ResourceSyncState::Ready,
                updated_at_ts: None,
                updated_at_full: String::new(),
                bound_policies: vec!["AutoTest".into()],
                rule_flags: String::new(),
                rule_order: None,
                item_count: Some(1),
                file_size_bytes: None,
                hit_count: 0,
                nodes: vec![ProxyNodePreview {
                    name: "SG-01".into(),
                    protocol: "ss".into(),
                    active_in_groups: vec![],
                }],
                from_module: None,
            },
        ];

        let opts = build_subscription_exit_options(&resources, &groups, true);
        assert_eq!(opts.len(), 2);
        assert_eq!(opts[0].existing_group.as_deref(), Some("机场A"));
        assert_eq!(opts[0].default_node, "JP-01");
        // AutoTest is url-test, not select -> should propose creating a new select group!
        assert!(opts[1].existing_group.is_none());
        assert_eq!(opts[1].suggested_group_name, "机场B");
        assert_eq!(opts[1].default_node, "SG-01");
    }

    #[test]
    fn validates_and_normalizes_capture_urls() {
        assert_eq!(normalize_capture_url("figma.com").unwrap(), "https://figma.com/");
        assert_eq!(
            normalize_capture_url("http://example.org/test").unwrap(),
            "http://example.org/test"
        );
        assert!(normalize_capture_url("file:///etc/passwd").is_err());
        assert!(normalize_capture_url("javascript:alert(1)").is_err());
        assert!(normalize_capture_url("").is_err());
    }

    #[test]
    fn append_summarize_preserves_prior_checks_and_marks_new_domains() {
        let r1 = CapturedRequest {
            id: "1".into(),
            numeric_id: 1,
            host: "www.figma.com".into(),
            process_name: "Google Chrome".into(),
            process_path: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into(),
            app_key: "/Applications/Google Chrome.app/".into(),
            up_bytes: 100,
            down_bytes: 2000,
            rule: "ChinaMax.list".into(),
            policy_group: "DIRECT".into(),
            final_node: "DIRECT".into(),
            failed: false,
            start_unix_ms: 1000,
        };
        let mut s1 = summarize_capture(
            &[r1.clone()],
            &HashSet::new(),
            CaptureMode::Web,
            "https://www.figma.com",
            BrowserFilter::Auto,
            None,
            &[],
            None,
        );
        assert_eq!(s1.web_domains.len(), 1);
        // User manually unchecks figma.com and switches it to Exact
        s1.web_domains[0].checked = false;
        s1.web_domains[0].match_kind = DomainMatchKind::Exact;
        for sub in &mut s1.web_domains[0].subdomains {
            sub.checked = false;
        }

        let r2 = CapturedRequest {
            id: "2".into(),
            numeric_id: 2,
            host: "cdn.figmacdn.com".into(),
            ..r1.clone()
        };
        let s2 = summarize_capture(
            &[r1, r2],
            &HashSet::new(),
            CaptureMode::Web,
            "https://www.figma.com",
            BrowserFilter::Auto,
            None,
            &[],
            Some(&s1.web_domains),
        );
        let figma = s2.web_domains.iter().find(|d| d.root == "figma.com").unwrap();
        assert!(!figma.checked);
        assert_eq!(figma.match_kind, DomainMatchKind::Exact);
        assert!(!figma.newly_appended);

        let cdn = s2.web_domains.iter().find(|d| d.root == "figmacdn.com").unwrap();
        assert!(cdn.checked);
        assert!(cdn.newly_appended);
    }

    #[test]
    fn batch_upsert_is_single_step_undoable() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        let profiles = temp.path().join("Profiles");
        std::fs::create_dir(&profiles).unwrap();
        std::fs::write(
            profiles.join("Test.conf"),
            "[Proxy Group]\nProxy = select, DIRECT\n[Rule]\nFINAL,Proxy\n",
        )
        .unwrap();
        let mut w = super::super::SurgeWorkspace::from_profile(
            "Test".into(),
            vec![],
            &profiles,
            &root,
        );
        let before = w.rules.clone();
        let added = w
            .upsert_batch_with_options(
                &[
                    (RuleType::DomainSuffix, "figma.com".into(), "extended-matching".into()),
                    (RuleType::Domain, "d123.cloudfront.net".into(), String::new()),
                ],
                "Proxy",
                "来自捕获: figma.com",
            )
            .unwrap();
        assert_eq!(added, 2);
        assert_eq!(w.rules.len(), before.len() + 2);
        assert!(w.undo());
        assert_eq!(w.rules, before);
    }
}
