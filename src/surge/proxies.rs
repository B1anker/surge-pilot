//! Generic management for local static `[Proxy]` entries, subscription proxy
//! cloning (with optional hostname-to-IP pinning), fallback group priority
//! ordering, and node billing-multiplier badge parsing.

use std::collections::HashMap;
use std::net::IpAddr;
use std::process::Command;

use super::{SURGE_CLI_PATH, has_surge_cli, is_mihomo_backend, split_surge_csv};

pub const COMMON_PROTOCOLS: [&str; 6] = ["ss", "trojan", "vmess", "socks5", "https", "snell"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalProxyNode {
    pub name: String,
    pub protocol: String,
    pub server: String,
    pub port: u16,
    /// Trailing key=value parameters after `protocol, server, port` (preserved verbatim).
    pub params: String,
    pub line_index: usize,
}

impl LocalProxyNode {
    pub fn endpoint(&self) -> String {
        format!("{}:{}", self.server, self.port)
    }

    pub fn is_ip_server(&self) -> bool {
        self.server.parse::<IpAddr>().is_ok()
    }

    /// Returns parameters with secret values redacted for safe display.
    pub fn masked_params(&self) -> String {
        mask_proxy_params(&self.params)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalProxyEdit {
    pub name: String,
    pub protocol: String,
    pub server: String,
    pub port: u16,
    /// If `Some`, replaces the trailing parameters; if `None` while editing an existing
    /// node, preserves the existing node's trailing parameters verbatim.
    pub params: Option<String>,
}

/// A subscription-provided proxy parsed from Surge's expanded `[Proxy]` section,
/// available for cloning into a local static node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubscriptionProxyItem {
    pub name: String,
    pub protocol: String,
    pub server: String,
    pub port: u16,
    pub params: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalProxySourceMatch {
    /// Matched subscription node display name (e.g. `🇺🇸 美国-纽约 01丨1x US`).
    pub source_name: String,
    /// Billing multiplier badge parsed from `source_name`, if present (`("1x", false)` / `("5x", true)`).
    pub rate_badge: Option<(String, bool)>,
}

fn normalize_proxy_protocol(proto: &str) -> &str {
    match proto.trim().to_ascii_lowercase().as_str() {
        "shadowsocks" | "ss" => "ss",
        "hysteria2" | "hy2" => "hysteria2",
        "trojan" => "trojan",
        "vmess" => "vmess",
        "vless" => "vless",
        "snell" => "snell",
        "tuic" => "tuic",
        "socks5" | "socks5-tls" => "socks5",
        "https" => "https",
        "http" => "http",
        _ => "",
    }
}

fn parse_param_kv_map(params: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for tok in split_surge_csv(params) {
        let Some((k, v)) = tok.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
        if !key.is_empty() && !val.is_empty() {
            map.insert(key, val);
        }
    }
    map
}

/// Identifies which subscription node a local static proxy was cloned from (e.g. to show
/// `🇺🇸 美国-纽约 01丨1x US` and its `1x`/`5x` multiplier next to `DNS Relay US`).
pub fn match_local_proxy_source(
    local: &LocalProxyNode,
    subs: &[SubscriptionProxyItem],
) -> Option<LocalProxySourceMatch> {
    let lp_proto = normalize_proxy_protocol(&local.protocol);
    let lp_raw_proto = local.protocol.trim().to_ascii_lowercase();
    let lp_kv = parse_param_kv_map(&local.params);
    let lp_pw = lp_kv.get("password");
    let lp_uuid = lp_kv.get("uuid");
    let lp_obfs_host = lp_kv.get("obfs-host");
    let lp_sni = lp_kv.get("sni").or_else(|| lp_kv.get("servername"));

    let mut candidates: Vec<(&SubscriptionProxyItem, i32)> = Vec::new();
    for sub in subs {
        if sub.name.eq_ignore_ascii_case(&local.name) || sub.port != local.port {
            continue;
        }
        let sp_proto = normalize_proxy_protocol(&sub.protocol);
        let proto_ok = if !lp_proto.is_empty() && !sp_proto.is_empty() {
            lp_proto == sp_proto
        } else {
            lp_raw_proto == sub.protocol.trim().to_ascii_lowercase()
        };
        if !proto_ok {
            continue;
        }

        let sp_kv = parse_param_kv_map(&sub.params);
        let sp_pw = sp_kv.get("password");
        let sp_uuid = sp_kv.get("uuid");
        let sp_obfs_host = sp_kv.get("obfs-host");
        let sp_sni = sp_kv.get("sni").or_else(|| sp_kv.get("servername"));

        let mut score = 0i32;
        if let (Some(a), Some(b)) = (lp_pw, sp_pw) {
            if a != b {
                continue;
            }
            score += 10;
        }
        if let (Some(a), Some(b)) = (lp_uuid, sp_uuid) {
            if !a.eq_ignore_ascii_case(b) {
                continue;
            }
            score += 10;
        }
        if let (Some(a), Some(b)) = (lp_obfs_host, sp_obfs_host) {
            if !a.eq_ignore_ascii_case(b) {
                continue;
            }
            score += 4;
        }
        if let (Some(a), Some(b)) = (lp_sni, sp_sni) {
            if a.eq_ignore_ascii_case(b) {
                score += 4;
            }
        }
        if local.server.eq_ignore_ascii_case(&sub.server) {
            score += 6;
        }
        candidates.push((sub, score));
    }

    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by(|a, b| b.1.cmp(&a.1));
    let (best, best_score) = candidates[0];
    // Require credential/server match, or a unique (protocol, port) match when credential-free.
    let cred_free = lp_pw.is_none() && lp_uuid.is_none();
    if best_score < 6 && !(cred_free && candidates.len() == 1) {
        return None;
    }
    Some(LocalProxySourceMatch {
        source_name: best.name.clone(),
        rate_badge: extract_rate_badge(&best.name),
    })
}

impl SubscriptionProxyItem {
    pub fn rate_badge(&self) -> Option<(String, bool)> {
        extract_rate_badge(&self.name)
    }
}

/// Extracts a billing multiplier token like `5x`, `10x`, `1.5x`, `2x` from a node name.
/// Returns `(label, is_high_cost)` where `is_high_cost` is true when multiplier >= 2.0.
pub fn extract_rate_badge(name: &str) -> Option<(String, bool)> {
    let bytes = name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut seen_dot = false;
            while i < bytes.len() {
                if bytes[i].is_ascii_digit() {
                    i += 1;
                } else if bytes[i] == b'.' && !seen_dot {
                    seen_dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            if i < bytes.len() && (bytes[i] == b'x' || bytes[i] == b'X') {
                let prev_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
                let next_ok = i + 1 >= bytes.len() || !bytes[i + 1].is_ascii_alphanumeric();
                if prev_ok && next_ok {
                    let num_str = &name[start..i];
                    if let Ok(val) = num_str.parse::<f32>() {
                        if val > 0.0 && val <= 100.0 {
                            return Some((format!("{num_str}x"), val >= 2.0));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

pub fn mask_proxy_params(params: &str) -> String {
    if params.trim().is_empty() {
        return String::new();
    }
    split_surge_csv(params)
        .into_iter()
        .map(|part| {
            if let Some((k, _)) = part.split_once('=') {
                let kl = k.trim().to_ascii_lowercase();
                if matches!(
                    kl.as_str(),
                    "password"
                        | "passwd"
                        | "obfs-password"
                        | "psk"
                        | "secret"
                        | "token"
                        | "username"
                        | "uuid"
                        | "private-key"
                ) {
                    return format!("{}=***", k.trim());
                }
            }
            part
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn parse_proxy_line(line: &str, line_index: usize) -> Option<LocalProxyNode> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
        return None;
    }
    let (lhs, rhs) = trimmed.split_once('=')?;
    let name = lhs.trim().to_string();
    if name.is_empty() {
        return None;
    }
    // Strip inline `#` comment outside quotes before splitting CSV.
    let rhs_clean = rhs.split(" # ").next().unwrap_or(rhs).trim();
    let parts = split_surge_csv(rhs_clean);
    if parts.len() < 3 {
        return None;
    }
    let protocol = parts[0].trim().to_ascii_lowercase();
    if matches!(protocol.as_str(), "direct" | "reject" | "reject-tinygif" | "reject-drop") {
        return None;
    }
    let server = parts[1].trim().to_string();
    let port: u16 = parts[2].trim().parse().ok()?;
    if server.is_empty() || port == 0 {
        return None;
    }
    let params = if parts.len() > 3 {
        parts[3..].join(", ")
    } else {
        String::new()
    };
    Some(LocalProxyNode {
        name,
        protocol,
        server,
        port,
        params,
        line_index,
    })
}

/// Parses static proxy entries declared directly inside the main profile's `[Proxy]` section.
/// Remote `#!include` lines and commented lines are left untouched and excluded.
pub fn parse_local_proxies(profile_text: &str) -> Vec<LocalProxyNode> {
    let mut in_proxy = false;
    let mut out = Vec::new();
    for (idx, line) in profile_text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_proxy = trimmed.eq_ignore_ascii_case("[Proxy]");
            continue;
        }
        if !in_proxy {
            continue;
        }
        if let Some(node) = parse_proxy_line(line, idx) {
            out.push(node);
        }
    }
    out
}

fn validate_edit(edit: &LocalProxyEdit) -> Result<(String, String, String, u16), String> {
    let name = edit.name.trim().to_string();
    if name.is_empty() || name.contains(['=', ',', '\r', '\n', '[', ']', '#']) {
        return Err("节点名称无效（不能包含 = , # [ ] 或换行）".into());
    }
    let protocol = edit.protocol.trim().to_ascii_lowercase();
    if protocol.is_empty()
        || !protocol
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err("协议类型无效，例如 ss、trojan、vmess、socks5、https".into());
    }
    let server = edit.server.trim().to_string();
    if server.is_empty() || server.contains([' ', ',', '\r', '\n', '#']) {
        return Err("请输入有效的服务器 IP 或域名".into());
    }
    if edit.port == 0 {
        return Err("端口号必须在 1–65535 之间".into());
    }
    if let Some(ref p) = edit.params {
        if p.contains(['\r', '\n']) {
            return Err("附加参数不能包含换行".into());
        }
    }
    Ok((name, protocol, server, edit.port))
}

fn format_proxy_line(name: &str, protocol: &str, server: &str, port: u16, params: &str) -> String {
    let params = params.trim().trim_start_matches(',').trim();
    if params.is_empty() {
        format!("{name} = {protocol}, {server}, {port}")
    } else {
        format!("{name} = {protocol}, {server}, {port}, {params}")
    }
}

/// Inserts a new local static proxy or updates an existing one in `[Proxy]`.
/// Preserves `#!include`, comments, line endings (`\r\n` vs `\n`), and all other sections.
pub fn upsert_local_proxy_in_text(
    profile_text: &str,
    old_name: Option<&str>,
    edit: &LocalProxyEdit,
) -> Result<String, String> {
    if profile_text
        .lines()
        .take(5)
        .any(|l| l.trim_start().starts_with("#!MANAGED-CONFIG"))
    {
        return Err("当前为托管配置（#!MANAGED-CONFIG），请先转为本地配置再修改节点".into());
    }
    let (name, protocol, server, port) = validate_edit(edit)?;
    let existing = parse_local_proxies(profile_text);

    // Check name collisions with other local static proxies.
    if existing.iter().any(|n| {
        n.name.eq_ignore_ascii_case(&name)
            && old_name.is_none_or(|old| !n.name.eq_ignore_ascii_case(old))
    }) {
        return Err(format!("已存在同名本地节点「{name}」"));
    }

    let line_ending = if profile_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let trailing_newline = profile_text.ends_with('\n');
    let mut lines: Vec<String> = profile_text
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();

    if let Some(target_old) = old_name {
        let found = existing
            .iter()
            .find(|n| n.name.eq_ignore_ascii_case(target_old))
            .ok_or_else(|| format!("未找到本地静态节点「{target_old}」"))?;
        let params = match &edit.params {
            Some(p) => p.as_str(),
            None => found.params.as_str(),
        };
        lines[found.line_index] = format_proxy_line(&name, &protocol, &server, port, params);
    } else {
        let proxy_header_idx = lines
            .iter()
            .position(|l| l.trim().eq_ignore_ascii_case("[Proxy]"))
            .ok_or("主配置中找不到 [Proxy] 段")?;
        let section_end = lines
            .iter()
            .enumerate()
            .skip(proxy_header_idx + 1)
            .find(|(_, l)| {
                let t = l.trim();
                t.starts_with('[') && t.ends_with(']')
            })
            .map(|(i, _)| i)
            .unwrap_or(lines.len());

        // Insert right after the last static proxy line, or right before the first `#!include`
        // inside `[Proxy]`, so local static nodes stay cleanly grouped above remote includes.
        let insert_idx = existing
            .last()
            .map(|n| n.line_index + 1)
            .or_else(|| {
                (proxy_header_idx + 1..section_end)
                    .find(|&i| lines[i].trim_start().starts_with("#!include"))
            })
            .unwrap_or(section_end);
        let params = edit.params.as_deref().unwrap_or("");
        lines.insert(
            insert_idx,
            format_proxy_line(&name, &protocol, &server, port, params),
        );
    }

    let mut out = lines.join(line_ending);
    if trailing_newline {
        out.push_str(line_ending);
    }
    Ok(out)
}

/// Deletes a local static proxy entry from `[Proxy]`.
pub fn delete_local_proxy_in_text(profile_text: &str, name: &str) -> Result<String, String> {
    if profile_text
        .lines()
        .take(5)
        .any(|l| l.trim_start().starts_with("#!MANAGED-CONFIG"))
    {
        return Err("当前为托管配置（#!MANAGED-CONFIG），不支持直接删除本地节点".into());
    }
    let existing = parse_local_proxies(profile_text);
    let found = existing
        .iter()
        .find(|n| n.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("未找到本地静态节点「{name}」"))?;

    let line_ending = if profile_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let trailing_newline = profile_text.ends_with('\n');
    let mut lines: Vec<String> = profile_text
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();
    lines.remove(found.line_index);
    let mut out = lines.join(line_ending);
    if trailing_newline {
        out.push_str(line_ending);
    }
    Ok(out)
}

/// Moves `member_name` to the first position of a `fallback` (or `select`) group's
/// explicit member list in `[Proxy Group]`. Preserves all `key=value` options and comments.
pub fn promote_group_member_in_text(
    profile_text: &str,
    group_name: &str,
    member_name: &str,
) -> Result<String, String> {
    if profile_text
        .lines()
        .take(5)
        .any(|l| l.trim_start().starts_with("#!MANAGED-CONFIG"))
    {
        return Err("当前为托管配置（#!MANAGED-CONFIG），请先转为本地配置再调整顺序".into());
    }
    let line_ending = if profile_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let trailing_newline = profile_text.ends_with('\n');
    let mut lines: Vec<String> = profile_text
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();

    let mut in_groups = false;
    let mut target_idx = None;
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_groups = trimmed.eq_ignore_ascii_case("[Proxy Group]");
            continue;
        }
        if !in_groups || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((lhs, _)) = trimmed.split_once('=') {
            if lhs.trim() == group_name {
                target_idx = Some(idx);
                break;
            }
        }
    }
    let idx = target_idx.ok_or_else(|| format!("主配置中未找到策略组「{group_name}」"))?;
    let line = lines[idx].clone();
    let (lhs, rhs_full) = line.split_once('=').ok_or("策略组行格式异常")?;
    let (rhs_body, comment) = match rhs_full.split_once(" #") {
        Some((b, c)) => (b.trim(), Some(format!(" #{c}"))),
        None => (rhs_full.trim(), None),
    };
    let parts = split_surge_csv(rhs_body);
    if parts.len() < 3 {
        return Err("该策略组没有足够的可排序成员".into());
    }
    let group_type = parts[0].trim();
    let mut members: Vec<String> = Vec::new();
    let mut attrs: Vec<String> = Vec::new();
    for part in &parts[1..] {
        if part.contains('=') {
            attrs.push(part.clone());
        } else {
            members.push(part.clone());
        }
    }
    let pos = members
        .iter()
        .position(|m| m.trim_matches('"') == member_name)
        .ok_or_else(|| format!("策略组「{group_name}」的静态成员中未找到「{member_name}」"))?;
    if pos == 0 {
        return Err(format!("「{member_name}」已经是首选节点"));
    }
    let chosen = members.remove(pos);
    members.insert(0, chosen);

    let mut rebuilt = vec![group_type.to_string()];
    rebuilt.extend(members);
    rebuilt.extend(attrs);
    let mut next_line = format!("{} = {}", lhs.trim(), rebuilt.join(", "));
    if let Some(c) = comment {
        next_line.push_str(&c);
    }
    lines[idx] = next_line;

    let mut out = lines.join(line_ending);
    if trailing_newline {
        out.push_str(line_ending);
    }
    Ok(out)
}

/// Fetches non-local subscription proxies from Surge's expanded `[Proxy]` section
/// or mihomo's cached `proxy-providers` YAML files.
pub fn fetch_subscription_proxies(local_names: &[String]) -> Vec<SubscriptionProxyItem> {
    if is_mihomo_backend() {
        return super::mihomo::fetch_subscription_proxies(local_names);
    }
    if !has_surge_cli() {
        return Vec::new();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["profile", "section", "get", "Proxy"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut out = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if let Some(node) = parse_proxy_line(line, idx) {
            if local_names
                .iter()
                .any(|ln| ln.eq_ignore_ascii_case(&node.name))
            {
                continue;
            }
            out.push(SubscriptionProxyItem {
                name: node.name,
                protocol: node.protocol,
                server: node.server,
                port: node.port,
                params: node.params,
            });
        }
    }
    out
}

/// Parses exact hostname CNAME/alias mappings from `[Host]` (e.g. `alias.net = real.net`)
/// so hostname-to-IP pinning follows subscription host overrides cleanly.
pub fn parse_host_aliases(hosts_text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in hosts_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.split('#').next().unwrap_or(v).trim().to_string();
        if !key.is_empty() && !key.starts_with("*.") && !val.is_empty() && !val.starts_with("server:") {
            map.insert(key, val);
        }
    }
    map
}

/// Resolves a proxy server hostname to an IPv4 address for optional IP pinning.
/// Follows Surge `[Host]` alias mappings first (e.g. obfuscated subscription domains),
/// then resolves via domestic DNS (`223.5.5.5`) or OS resolver.
pub fn resolve_server_to_ipv4(server: &str) -> Result<String, String> {
    let clean = server.trim();
    if clean.parse::<IpAddr>().is_ok() {
        return Ok(clean.to_string());
    }
    let mut target = clean.to_string();
    if is_mihomo_backend() {
        for _ in 0..4 {
            let Some(mapped) = super::mihomo::lookup_host_alias(&target) else {
                break;
            };
            if mapped.parse::<IpAddr>().is_ok() {
                return Ok(mapped);
            }
            target = mapped;
        }
    } else if has_surge_cli() {
        if let Ok(out) = Command::new(SURGE_CLI_PATH)
            .args(["profile", "section", "get", "Host"])
            .output()
        {
            if out.status.success() {
                let aliases = parse_host_aliases(&String::from_utf8_lossy(&out.stdout));
                for _ in 0..4 {
                    let key = target.to_ascii_lowercase();
                    let Some(mapped) = aliases.get(&key) else {
                        break;
                    };
                    if mapped.parse::<IpAddr>().is_ok() {
                        return Ok(mapped.clone());
                    }
                    target = mapped.clone();
                }
            }
        }
    }
    // Try direct UDP DNS query to 223.5.5.5 first (avoids Fake-IP 198.18.x.x from Surge/mihomo TUN).
    if let Ok((ips, _, _)) = crate::platform::query_udp_dns_a(
        "223.5.5.5",
        &target,
        std::time::Duration::from_secs(3),
    ) {
        if let Some(ip) = ips.into_iter().find(|ip| !ip.starts_with("198.18.")) {
            return Ok(ip);
        }
    }
    // Fallback to mihomo `/dns/query` or Surge CLI dns lookup.
    if is_mihomo_backend() {
        if let Ok((ips, _)) = super::mihomo::query_dns_ips(&target) {
            if let Some(ip) = ips
                .into_iter()
                .find(|ip| ip.parse::<IpAddr>().is_ok() && !ip.starts_with("198.18."))
            {
                return Ok(ip);
            }
        }
    } else if has_surge_cli() {
        if let Ok(out) = Command::new(SURGE_CLI_PATH)
            .args(["dns", "lookup", &target])
            .output()
        {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                for line in stdout.lines() {
                    if let Some(rest) = line.trim().strip_prefix("A:") {
                        if let Some(ip) = rest
                            .split(',')
                            .map(str::trim)
                            .find(|s| s.parse::<IpAddr>().is_ok() && !s.starts_with("198.18."))
                        {
                            return Ok(ip.to_string());
                        }
                    }
                }
            }
        }
    }
    Err(format!("未能解析「{target}」的真实 IPv4 地址，请手动填写 IP"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
[General]
ipv6 = false

[Proxy]
DNS Relay US = ss, 183.134.24.58, 13301, encrypt-method=aes-128-gcm, password=secret123, obfs=http, udp-relay=true
DNS Relay HK = ss, 183.134.24.3, 12022, encrypt-method=aes-128-gcm, password=secret123, obfs=http, udp-relay=true
# remote subscription
#!include https://example.com/sub.conf

[Proxy Group]
Proxy = select, include-all-proxies=true
DNS Relay = fallback, \"DNS Relay US\", \"DNS Relay HK\", url=https://1.1.1.1/cdn-cgi/trace, interval=300, timeout=5

[Rule]
FINAL,Proxy
";

    #[test]
    fn parses_local_static_proxies_and_masks_secrets() {
        let nodes = parse_local_proxies(SAMPLE);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].name, "DNS Relay US");
        assert_eq!(nodes[0].protocol, "ss");
        assert_eq!(nodes[0].server, "183.134.24.58");
        assert_eq!(nodes[0].port, 13301);
        assert!(nodes[0].masked_params().contains("password=***"));
        assert!(!nodes[0].masked_params().contains("secret123"));
    }

    #[test]
    fn edits_local_proxy_preserving_secret_params_and_includes() {
        let updated = upsert_local_proxy_in_text(
            SAMPLE,
            Some("DNS Relay US"),
            &LocalProxyEdit {
                name: "DNS Relay US".into(),
                protocol: "ss".into(),
                server: "183.134.24.58".into(),
                port: 13006,
                params: None,
            },
        )
        .unwrap();
        assert!(updated.contains("DNS Relay US = ss, 183.134.24.58, 13006, encrypt-method=aes-128-gcm, password=secret123, obfs=http, udp-relay=true"));
        assert!(updated.contains("#!include https://example.com/sub.conf"));
    }

    #[test]
    fn inserts_and_deletes_local_proxy_above_remote_include() {
        let added = upsert_local_proxy_in_text(
            SAMPLE,
            None,
            &LocalProxyEdit {
                name: "HomeStatic".into(),
                protocol: "trojan".into(),
                server: "203.0.113.10".into(),
                port: 443,
                params: Some("password=mypw".into()),
            },
        )
        .unwrap();
        let home_pos = added.find("HomeStatic = trojan, 203.0.113.10, 443, password=mypw").unwrap();
        let inc_pos = added.find("#!include https://example.com/sub.conf").unwrap();
        assert!(home_pos < inc_pos);

        let deleted = delete_local_proxy_in_text(&added, "HomeStatic").unwrap();
        assert!(!deleted.contains("HomeStatic"));
        assert_eq!(deleted, SAMPLE);
    }

    #[test]
    fn promotes_fallback_member_to_first_preserving_options() {
        let promoted = promote_group_member_in_text(SAMPLE, "DNS Relay", "DNS Relay HK").unwrap();
        assert!(promoted.contains(
            "DNS Relay = fallback, \"DNS Relay HK\", \"DNS Relay US\", url=https://1.1.1.1/cdn-cgi/trace, interval=300, timeout=5"
        ));
    }

    #[test]
    fn extracts_rate_badges_cleanly() {
        assert_eq!(
            extract_rate_badge("🇺🇸 美国-家宽 05丨5x US"),
            Some(("5x".into(), true))
        );
        assert_eq!(
            extract_rate_badge("🇭🇰 香港 01丨1x HK"),
            Some(("1x".into(), false))
        );
        assert_eq!(
            extract_rate_badge("🇸🇬 新加坡家宽 01丨10x SG"),
            Some(("10x".into(), true))
        );
        assert_eq!(extract_rate_badge("DNS Relay HK"), None);
    }

    #[test]
    fn masks_uuid_and_private_key_in_proxy_params() {
        let masked = mask_proxy_params(
            "uuid=11111111-2222-3333-4444-555555555555, private-key=supersecretkey, tls=true, cipher=aes-128-gcm",
        );
        assert!(!masked.contains("11111111"));
        assert!(!masked.contains("supersecretkey"));
        assert!(masked.contains("uuid=***"));
        assert!(masked.contains("private-key=***"));
        assert!(masked.contains("tls=true"));
        assert!(masked.contains("cipher=aes-128-gcm"));
    }

    #[test]
    fn matches_local_proxy_to_subscription_source_and_rate_badge() {
        let local = LocalProxyNode {
            name: "DNS Relay US".into(),
            protocol: "ss".into(),
            server: "183.134.24.58".into(),
            port: 13006,
            params: "encrypt-method=aes-128-gcm, password=pw1, obfs=http, obfs-host=a.ms.com, udp-relay=true".into(),
            line_index: 1,
        };
        let subs = vec![
            SubscriptionProxyItem {
                name: "🇺🇸 美国-圣何塞丨5x US".into(),
                protocol: "ss".into(),
                server: "entry.example.net".into(),
                port: 13107,
                params: "encrypt-method=aes-128-gcm, password=pw1, obfs=http, obfs-host=a.ms.com".into(),
            },
            SubscriptionProxyItem {
                name: "🇺🇸 美国-纽约 01丨1x US".into(),
                protocol: "ss".into(),
                server: "entry.example.net".into(),
                port: 13006,
                params: "cipher=aes-128-gcm, password=pw1, obfs=http, obfs-host=a.ms.com, udp=true".into(),
            },
            SubscriptionProxyItem {
                name: "Other Airport 13006".into(),
                protocol: "ss".into(),
                server: "other.example.net".into(),
                port: 13006,
                params: "cipher=aes-128-gcm, password=wrongpw".into(),
            },
        ];

        let matched = match_local_proxy_source(&local, &subs).unwrap();
        assert_eq!(matched.source_name, "🇺🇸 美国-纽约 01丨1x US");
        assert_eq!(matched.rate_badge, Some(("1x".into(), false)));
    }
}
