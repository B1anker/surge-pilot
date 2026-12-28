use super::super::split_surge_csv;
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
struct ParsedSurge {
    allow_lan: bool,
    http_port: Option<u16>,
    socks_port: Option<u16>,
    ipv6: bool,
    block_quic: bool,
    doh_server: Option<String>,
    doh_policy: Option<String>,
    default_dns: Vec<String>,
    tun_excluded_routes: Vec<String>,
    always_real_ip: Vec<String>,
    proxy_test_url: String,
    manual_proxies: Vec<String>,
    manual_proxy_names: Vec<String>,
    proxy_includes: Vec<String>,
    proxy_groups: Vec<ParsedGroup>,
    rules: Vec<String>,
    rule_providers: Vec<(String, String)>, // (provider_name, url)
    nameserver_policy_lines: Vec<String>,
    host_lines: Vec<String>,
}

struct ParsedGroup {
    name: String,
    kind: String,
    members: Vec<String>,
    include_all_proxies: bool,
    policy_path: Option<String>,
    url: Option<String>,
    interval: Option<u64>,
}

/// Converts a Surge external proxy list (`Name = ss, server, port, ...` per line)
/// into a mihomo `proxy-provider` YAML document (`proxies: [...]`).
pub fn convert_surge_proxy_list_to_provider_yaml(list_text: &str) -> String {
    let mut parsed = ParsedSurge::default();
    for raw in list_text.lines() {
        parse_proxy_line(raw.trim(), &mut parsed);
    }
    if parsed.manual_proxies.is_empty() {
        return "proxies: []\n".to_string();
    }
    format!("proxies:\n{}\n", parsed.manual_proxies.join("\n"))
}

/// Converts a Surge `.conf` (such as an exported Final Config from Surge Pilot)
/// into a clean, comment-preserving Windows mihomo / FlClash `config.yaml`.
pub fn convert_surge_to_mihomo_yaml(surge_text: &str) -> String {
    let mut parsed = ParsedSurge {
        proxy_test_url: "http://www.gstatic.com/generate_204".to_string(),
        ..Default::default()
    };

    let mut section = String::new();
    let mut seen_rule_providers = HashSet::new();
    let mut seen_win_procs: HashSet<(String, String)> = HashSet::new();

    for raw in surge_text.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed.to_ascii_lowercase();
            continue;
        }
        match section.as_str() {
            "[general]" => parse_general_line(trimmed, &mut parsed),
            "[proxy]" => parse_proxy_line(trimmed, &mut parsed),
            "[proxy group]" => parse_group_line(trimmed, &mut parsed),
            "[rule]" => parse_rule_line(
                trimmed,
                &mut parsed,
                &mut seen_rule_providers,
                &mut seen_win_procs,
            ),
            "[host]" => parse_host_line(trimmed, &mut parsed),
            _ => {}
        }
    }

    render_mihomo_yaml(&parsed)
}

fn parse_general_line(line: &str, out: &mut ParsedSurge) {
    if line.is_empty() || line.starts_with('#') {
        return;
    }
    let Some((k, v)) = line.split_once('=') else {
        return;
    };
    let key = k.trim().to_ascii_lowercase();
    let val = v.trim();
    match key.as_str() {
        "allow-wifi-access" => out.allow_lan = val.eq_ignore_ascii_case("true"),
        "wifi-access-http-port" => out.http_port = val.parse().ok(),
        "wifi-access-socks5-port" => out.socks_port = val.parse().ok(),
        "ipv6" => out.ipv6 = val.eq_ignore_ascii_case("true"),
        "block-quic" => out.block_quic = !val.eq_ignore_ascii_case("false"),
        "encrypted-dns-server" => {
            if let Some(first) = val.split(',').next().map(str::trim).filter(|s| !s.is_empty()) {
                out.doh_server = Some(first.to_string());
            }
        }
        "dns-server" => {
            for s in val.split(',').map(str::trim) {
                if !s.is_empty() && !s.eq_ignore_ascii_case("system") {
                    out.default_dns.push(s.to_string());
                }
            }
        }
        "tun-excluded-routes" => {
            for s in val.split(',').map(str::trim) {
                if !s.is_empty() {
                    out.tun_excluded_routes.push(s.to_string());
                }
            }
        }
        "always-real-ip" => {
            for s in val.split(',').map(str::trim) {
                if !s.is_empty() {
                    out.always_real_ip.push(s.to_string());
                }
            }
        }
        "proxy-test-url" if !val.is_empty() => out.proxy_test_url = val.to_string(),
        _ => {}
    }
}

fn parse_proxy_line(line: &str, out: &mut ParsedSurge) {
    if line.is_empty() {
        return;
    }
    if let Some(rest) = line.strip_prefix("#!include") {
        let link = rest.trim();
        if link.starts_with("http://") || link.starts_with("https://") {
            let clash_url = rewrite_surge_sub_to_clash(link);
            out.proxy_includes.push(clash_url);
        }
        return;
    }
    if line.starts_with('#') {
        return;
    }
    let Some((name, rhs)) = line.split_once('=') else {
        return;
    };
    let name = name.trim();
    let parts = split_surge_csv(rhs);
    if parts.len() < 3 {
        return;
    }
    let proto = parts[0].trim().to_ascii_lowercase();
    let server = parts[1].trim();
    let port = parts[2].trim();

    let mut kv = BTreeMap::new();
    for item in &parts[3..] {
        if let Some((k, v)) = item.split_once('=') {
            kv.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let before_len = out.manual_proxies.len();

    match proto.as_str() {
        "ss" => {
            let cipher = kv
                .get("encrypt-method")
                .map(String::as_str)
                .unwrap_or("aes-128-gcm");
            let password = kv.get("password").map(String::as_str).unwrap_or("");
            let udp = kv
                .get("udp-relay")
                .is_some_and(|v| v.eq_ignore_ascii_case("true"));
            let mut yaml = format!(
                "  - name: {}\n    type: ss\n    server: {server}\n    port: {port}\n    cipher: {cipher}\n    password: {}\n    udp: {udp}",
                yaml_quote(name),
                yaml_quote(password)
            );
            if let Some(obfs) = kv.get("obfs") {
                yaml.push_str(&format!("\n    plugin: obfs\n    plugin-opts:\n      mode: {obfs}"));
                if let Some(host) = kv.get("obfs-host") {
                    yaml.push_str(&format!("\n      host: {host}"));
                }
            }
            out.manual_proxies.push(yaml);
        }
        "trojan" => {
            let password = kv.get("password").map(String::as_str).unwrap_or("");
            let sni = kv.get("sni").map(String::as_str).unwrap_or(server);
            let yaml = format!(
                "  - name: {}\n    type: trojan\n    server: {server}\n    port: {port}\n    password: {}\n    sni: {sni}\n    udp: true",
                yaml_quote(name),
                yaml_quote(password)
            );
            out.manual_proxies.push(yaml);
        }
        "socks5" | "http" => {
            let yaml = format!(
                "  - name: {}\n    type: {proto}\n    server: {server}\n    port: {port}",
                yaml_quote(name)
            );
            out.manual_proxies.push(yaml);
        }
        _ => {}
    }
    if out.manual_proxies.len() > before_len {
        out.manual_proxy_names.push(name.to_string());
    }
}

fn rewrite_surge_sub_to_clash(raw: &str) -> String {
    // mihomo understands full Clash.Meta YAML (proxies + proxy-groups). Several subconverter
    // endpoints reject `target=clash` (HTTP 400) while serving `target=clashmeta`, so prefer
    // `clashmeta` when converting a Surge subscription link for a mihomo http provider.
    if raw.contains("target=surge") {
        raw.replace("target=surge", "target=clashmeta")
    } else {
        raw.to_string()
    }
}

fn parse_group_line(line: &str, out: &mut ParsedSurge) {
    if line.is_empty() || line.starts_with('#') {
        return;
    }
    let Some((name, rhs)) = line.split_once('=') else {
        return;
    };
    let parts = split_surge_csv(rhs);
    if parts.is_empty() {
        return;
    }
    let kind = match parts[0].trim().to_ascii_lowercase().as_str() {
        "select" => "select",
        "fallback" => "fallback",
        "url-test" => "url-test",
        "load-balance" => "load-balance",
        _ => "select",
    }
    .to_string();

    let mut members = Vec::new();
    let mut include_all_proxies = false;
    let mut policy_path = None;
    let mut url = None;
    let mut interval = None;

    for item in &parts[1..] {
        let t = item.trim();
        if let Some((k, v)) = t.split_once('=') {
            match k.trim().to_ascii_lowercase().as_str() {
                "include-all-proxies" => include_all_proxies = v.trim().eq_ignore_ascii_case("true"),
                "policy-path" => policy_path = Some(v.trim().trim_matches('"').to_string()),
                "url" => url = Some(v.trim().to_string()),
                "interval" => interval = v.trim().parse().ok(),
                _ => {}
            }
        } else if !t.is_empty() {
            members.push(t.trim_matches('"').to_string());
        }
    }

    out.proxy_groups.push(ParsedGroup {
        name: name.trim().to_string(),
        kind,
        members,
        include_all_proxies,
        policy_path,
        url,
        interval,
    });
}

pub(crate) fn map_macos_process_to_windows(raw: &str) -> Option<String> {
    let clean = raw.trim().trim_matches('"');
    let lower = clean.to_ascii_lowercase();

    // Known app mappings from macOS bundle/binary names to Windows `.exe` names
    let known: &[(&str, &str)] = &[
        ("sunbrowser", "SunBrowser.exe"),
        ("wechatappex", "WeChatAppEx.exe"),
        ("wechat", "WeChat.exe"),
        ("qqmusic", "QQMusic.exe"),
        ("qq", "QQ.exe"),
        ("claude", "claude.exe"),
        ("chatgpt", "ChatGPT.exe"),
        ("codex", "codex.exe"),
        ("cursor-agent", "cursor-agent.exe"),
        ("cursor", "Cursor.exe"),
        ("antigravity", "Antigravity.exe"),
        ("agy", "agy.exe"),
        ("grok bot", "Grok Bot.exe"),
        ("cmux", "cmux.exe"),
        ("gemini", "gemini.exe"),
        ("git-remote-http", "git-remote-http.exe"),
    ];
    for (needle, exe) in known {
        if lower == *needle
            || lower == format!("{needle}*")
            || lower.contains(&format!("/{needle}.app"))
            || lower.contains(&format!("/{needle}/"))
            || lower.ends_with(&format!("/{needle}"))
        {
            return Some((*exe).to_string());
        }
    }

    // Drop macOS-only paths that have no direct Windows equivalent
    if clean.starts_with("/Applications/")
        || clean.starts_with("/Users/")
        || clean.starts_with("/System/")
    {
        return None;
    }
    if lower.ends_with(".exe") {
        return Some(clean.to_string());
    }
    Some(format!("{clean}.exe"))
}

fn parse_rule_line(
    line: &str,
    out: &mut ParsedSurge,
    seen_rule_providers: &mut HashSet<String>,
    seen_win_procs: &mut HashSet<(String, String)>,
) {
    if line.is_empty() {
        return;
    }
    if line.starts_with('#') {
        // Keep section header comments for readability.
        if line.contains("===") {
            out.rules.push(format!("  {line}"));
        }
        return;
    }

    // Separate inline comment
    let (body, note) = match line.find(" # ") {
        Some(idx) => (line[..idx].trim(), Some(line[idx + 3..].trim())),
        None => (line, None),
    };

    // Detect `AND,((PROTOCOL,DOH),...),<Group>` -> bind DoH server to that group directly in `dns.nameserver`
    let upper = body.to_ascii_uppercase();
    if upper.starts_with("AND,") && upper.contains("PROTOCOL,DOH") {
        if let Some(group) = body.rsplit(',').next().map(str::trim).map(|g| g.trim_matches('"').trim()) {
            if !group.is_empty() {
                out.doh_policy = Some(group.to_string());
            }
        }
        return;
    }

    let parts = split_surge_csv(body);
    if parts.is_empty() {
        return;
    }
    let kw = parts[0].trim().to_ascii_uppercase();
    let suffix_note = note.map(|n| format!(" # {n}")).unwrap_or_default();

    match kw.as_str() {
        "RULE-SET" if parts.len() >= 3 => {
            let target = parts[1].trim();
            let group = parts[2].trim().trim_matches('"').trim();
            if target.eq_ignore_ascii_case("LAN") {
                out.rules.push(format!("  - GEOSITE,private,{group}"));
                out.rules.push(format!("  - GEOIP,private,{group},no-resolve"));
                return;
            }
            if target.starts_with("http://") || target.starts_with("https://") {
                let name = ruleset_provider_name(target);
                if seen_rule_providers.insert(name.clone()) {
                    out.rule_providers.push((name.clone(), target.to_string()));
                }
                out.rules.push(format!("  - RULE-SET,{name},{group}{suffix_note}"));
            }
        }
        "PROCESS-NAME" if parts.len() >= 3 => {
            let group = parts[2].trim().trim_matches('"').trim();
            if let Some(exe) = map_macos_process_to_windows(parts[1].trim()) {
                if seen_win_procs.insert((exe.to_ascii_lowercase(), group.to_string())) {
                    out.rules
                        .push(format!("  - PROCESS-NAME,{exe},{group}{suffix_note}"));
                }
            }
        }
        "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" if parts.len() >= 3 => {
            let val = parts[1].trim();
            let group = parts[2].trim().trim_matches('"').trim();
            out.rules
                .push(format!("  - {kw},{val},{group}{suffix_note}"));
        }
        "DEST-PORT" | "DST-PORT" if parts.len() >= 3 => {
            let port = parts[1].trim();
            let group = parts[2].trim().trim_matches('"').trim();
            out.rules
                .push(format!("  - DST-PORT,{port},{group}{suffix_note}"));
        }
        "IN-PORT" if parts.len() >= 3 => {
            let port = parts[1].trim();
            let group = parts[2].trim().trim_matches('"').trim();
            out.rules
                .push(format!("  - IN-PORT,{port},{group}{suffix_note}"));
        }
        "GEOIP" if parts.len() >= 3 => {
            let code = parts[1].trim();
            let group = parts[2].trim().trim_matches('"').trim();
            out.rules
                .push(format!("  - GEOIP,{code},{group}{suffix_note}"));
        }
        "FINAL" | "MATCH" if parts.len() >= 2 => {
            let group = parts[1].trim().trim_matches('"').trim();
            out.rules.push(format!("  - MATCH,{group}{suffix_note}"));
        }
        _ => {}
    }
}

fn ruleset_provider_name(url: &str) -> String {
    let seg = url
        .split('?')
        .next()
        .unwrap_or(url)
        .rsplit('/')
        .next()
        .unwrap_or("ruleset");
    seg.strip_suffix(".list")
        .or_else(|| seg.strip_suffix(".yaml"))
        .or_else(|| seg.strip_suffix(".txt"))
        .unwrap_or(seg)
        .to_string()
}

fn parse_host_line(line: &str, out: &mut ParsedSurge) {
    if line.is_empty() {
        return;
    }
    if line.starts_with("#!include") {
        return;
    }
    if line.starts_with('#') {
        if !line.contains("===") {
            out.nameserver_policy_lines.push(format!("    {line}"));
        }
        return;
    }
    let Some((k, v)) = line.split_once('=') else {
        return;
    };
    let domain = k.trim();
    let target = v.trim();
    if let Some(dns_ip) = target.strip_prefix("server:") {
        let key = if domain.contains('*') {
            format!("'{domain}'")
        } else {
            domain.to_string()
        };
        out.nameserver_policy_lines
            .push(format!("    {key}: {}", dns_ip.trim()));
    } else if !domain.is_empty() && !target.is_empty() {
        let key = if domain.contains('*') {
            format!("'{domain}'")
        } else {
            domain.to_string()
        };
        out.host_lines.push(format!("  {key}: {target}"));
    }
}

fn yaml_quote(s: &str) -> String {
    if s.is_empty()
        || s.contains([':', '#', '\'', '"', '{', '}', '[', ']', ',', '*', '&', '!'])
        || s.starts_with(' ')
        || s.ends_with(' ')
    {
        format!("'{}'", s.replace('\'', "''"))
    } else {
        s.to_string()
    }
}

fn render_mihomo_yaml(p: &ParsedSurge) -> String {
    let mut out = Vec::new();
    out.push("# Generated by Surge Pilot (Surge -> Windows mihomo / FlClash)".to_string());
    out.push(format!("mixed-port: {}", p.http_port.unwrap_or(7890)));
    if let Some(socks) = p.socks_port {
        out.push(format!("socks-port: {socks}"));
    }
    out.push(format!("allow-lan: {}", p.allow_lan));
    out.push("mode: rule".to_string());
    out.push("log-level: info".to_string());
    out.push(format!("ipv6: {}", p.ipv6));
    out.push("external-controller: 127.0.0.1:9090".to_string());
    out.push("secret: ''".to_string());
    out.push(String::new());

    // Sniffer (mihomo equivalent of Surge's extended-matching for SNI/Host)
    out.push("sniffer:".to_string());
    out.push("  enable: true".to_string());
    out.push("  parse-pure-ip: true".to_string());
    out.push("  sniff:".to_string());
    out.push("    HTTP:".to_string());
    out.push("      ports: [80, 8080-8880]".to_string());
    out.push("      override-destination: true".to_string());
    out.push("    TLS:".to_string());
    out.push("      ports: [443, 8443]".to_string());
    out.push("    QUIC:".to_string());
    out.push("      ports: [443, 8443]".to_string());
    out.push(String::new());

    // TUN config with excluded routes (Tailscale + LAN)
    out.push("tun:".to_string());
    out.push("  enable: true".to_string());
    out.push("  stack: mixed".to_string());
    out.push("  auto-route: true".to_string());
    out.push("  auto-detect-interface: true".to_string());
    if !p.tun_excluded_routes.is_empty() {
        out.push("  route-exclude-address:".to_string());
        for cidr in &p.tun_excluded_routes {
            out.push(format!("    - {cidr}"));
        }
    }
    out.push(String::new());

    // DNS config
    out.push("dns:".to_string());
    out.push("  enable: true".to_string());
    out.push(format!("  ipv6: {}", p.ipv6));
    out.push("  enhanced-mode: fake-ip".to_string());
    out.push("  fake-ip-range: 198.18.0.1/16".to_string());
    let mut fake_ip_filter = vec![
        "'*.lan'".to_string(),
        "'*.local'".to_string(),
        "'localhost.ptlogin2.qq.com'".to_string(),
    ];
    for pat in &p.always_real_ip {
        let q = format!("'{pat}'");
        if !fake_ip_filter.contains(&q) {
            fake_ip_filter.push(q);
        }
    }
    out.push("  fake-ip-filter:".to_string());
    for f in fake_ip_filter {
        out.push(format!("    - {f}"));
    }

    let default_dns = if p.default_dns.is_empty() {
        vec!["223.5.5.5".to_string(), "114.114.114.114".to_string()]
    } else {
        p.default_dns.clone()
    };
    out.push("  default-nameserver:".to_string());
    for d in &default_dns {
        out.push(format!("    - {d}"));
    }
    out.push("  proxy-server-nameserver:".to_string());
    for d in &default_dns {
        out.push(format!("    - {d}"));
    }
    out.push("  nameserver:".to_string());
    if let Some(doh) = &p.doh_server {
        if let Some(policy) = &p.doh_policy {
            out.push(format!("    - '{doh}#{policy}'"));
        } else {
            out.push(format!("    - {doh}"));
        }
    } else {
        out.push("    - https://1.1.1.1/dns-query".to_string());
    }
    if !p.nameserver_policy_lines.is_empty() {
        out.push("  nameserver-policy:".to_string());
        out.extend(p.nameserver_policy_lines.iter().cloned());
    }
    out.push(String::new());

    if !p.host_lines.is_empty() {
        out.push("hosts:".to_string());
        out.extend(p.host_lines.iter().cloned());
        out.push(String::new());
    }

    if !p.manual_proxies.is_empty() {
        out.push("proxies:".to_string());
        out.extend(p.manual_proxies.iter().cloned());
        out.push(String::new());
    }

    // Proxy providers (main subscription + isolated policy-path groups)
    let has_main_sub = !p.proxy_includes.is_empty();
    let isolated_providers: Vec<(&str, &str)> = p
        .proxy_groups
        .iter()
        .filter_map(|g| g.policy_path.as_deref().map(|path| (g.name.as_str(), path)))
        .collect();
    if has_main_sub || !isolated_providers.is_empty() {
        out.push("proxy-providers:".to_string());
        for (idx, url) in p.proxy_includes.iter().enumerate() {
            let name = if idx == 0 {
                "main".to_string()
            } else {
                format!("sub_{}", idx + 1)
            };
            out.push(format!("  {name}:"));
            out.push("    type: http".to_string());
            out.push(format!("    url: {}", yaml_quote(url)));
            out.push(format!("    path: ./providers/{name}.yaml"));
            out.push("    interval: 3600".to_string());
            out.push("    health-check:".to_string());
            out.push("      enable: true".to_string());
            out.push(format!("      url: {}", p.proxy_test_url));
            out.push("      interval: 300".to_string());
        }
        for (name, path) in &isolated_providers {
            out.push(format!("  {}:", yaml_quote(name)));
            if path.starts_with("http://") || path.starts_with("https://") {
                out.push("    type: http".to_string());
                out.push(format!("    url: {}", yaml_quote(&rewrite_surge_sub_to_clash(path))));
                out.push(format!("    path: ./providers/{name}.yaml"));
                out.push("    interval: 3600".to_string());
            } else {
                out.push("    type: file".to_string());
                out.push(format!("    path: ./providers/{path}"));
            }
        }
        out.push(String::new());
    }

    // Proxy groups
    if !p.proxy_groups.is_empty() {
        out.push("proxy-groups:".to_string());
        for g in &p.proxy_groups {
            out.push(format!("  - name: {}", yaml_quote(&g.name)));
            out.push(format!("    type: {}", g.kind));
            if let Some(url) = &g.url {
                out.push(format!("    url: {url}"));
            }
            if let Some(interval) = g.interval {
                out.push(format!("    interval: {interval}"));
            }
            let mut members = g.members.clone();
            // Without an http proxy-provider backing `include-all-proxies`, include every
            // converted manual proxy explicitly (mirrors Surge include-all-proxies=true).
            if g.include_all_proxies && !has_main_sub {
                for n in &p.manual_proxy_names {
                    if !members.contains(n) {
                        members.push(n.clone());
                    }
                }
            }
            if !members.is_empty() {
                out.push("    proxies:".to_string());
                for m in &members {
                    out.push(format!("      - {}", yaml_quote(m)));
                }
            }
            let mut uses = Vec::new();
            if g.include_all_proxies && has_main_sub {
                for idx in 0..p.proxy_includes.len() {
                    uses.push(if idx == 0 {
                        "main".to_string()
                    } else {
                        format!("sub_{}", idx + 1)
                    });
                }
            }
            if g.policy_path.is_some() {
                uses.push(g.name.clone());
            }
            if !uses.is_empty() {
                out.push("    use:".to_string());
                for u in uses {
                    out.push(format!("      - {}", yaml_quote(&u)));
                }
            }
        }
        out.push(String::new());
    }

    // Rule providers
    if !p.rule_providers.is_empty() {
        out.push("rule-providers:".to_string());
        for (name, url) in &p.rule_providers {
            out.push(format!("  {}:", yaml_quote(name)));
            out.push("    type: http".to_string());
            out.push("    behavior: classical".to_string());
            out.push("    format: text".to_string());
            out.push(format!("    url: {}", yaml_quote(url)));
            out.push(format!("    path: ./rulesets/{name}.list"));
            out.push("    interval: 86400".to_string());
        }
        out.push(String::new());
    }

    // Rules
    out.push("rules:".to_string());
    if p.block_quic {
        out.push("  # 阻止 QUIC (UDP 443) 回落至 TCP，等价于 Surge block-quic".to_string());
        out.push("  - AND,((NETWORK,UDP),(DST-PORT,443)),REJECT".to_string());
    }
    out.extend(p.rules.iter().cloned());

    out.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_multi_group_surge_config_to_windows_mihomo_yaml() {
        let surge = r#"[General]
block-quic = all-proxy
encrypted-dns-server = https://1.1.1.1/dns-query
dns-server = 223.5.5.5, 114.114.114.114
tun-excluded-routes = 100.64.0.0/10, 192.168.0.0/16
always-real-ip = *.taildemo.ts.net
allow-wifi-access = true
wifi-access-http-port = 6152
wifi-access-socks5-port = 6153

[Proxy]
DNS Relay US = ss, 1.2.3.4, 13301, encrypt-method=aes-128-gcm, password=demo-pass, obfs=http, obfs-host=example.com, udp-relay=true
#!include https://sub.example.com/api?token=demo&target=surge

[Proxy Group]
DNS Relay = fallback, "DNS Relay US", url=https://1.1.1.1/cdn-cgi/trace, interval=300
Proxy = select, include-all-proxies=true
AI = select, Proxy, include-all-proxies=true
小飞象 = select, policy-path=XFX.list

[Rule]
AND,((PROTOCOL,DOH), (IP-CIDR,1.1.1.1/32,no-resolve)),DNS Relay
RULE-SET,LAN,DIRECT
PROCESS-NAME,SunBrowser*,Ads
PROCESS-NAME,/Applications/Cursor.app/,AI
DEST-PORT,22,DIRECT
DOMAIN-SUFFIX,openai.com,AI,extended-matching # AI
RULE-SET,https://cdn.example.com/Google.list,AI
GEOIP,CN,DIRECT
FINAL,Proxy,dns-failed

[Host]
*.taildemo.ts.net = server:100.100.100.100
# 字节系
*.jianying.com = server:223.5.5.5
nas.local = 192.168.1.5
"#;

        let yaml = convert_surge_to_mihomo_yaml(surge);
        assert!(yaml.contains("https://1.1.1.1/dns-query#DNS Relay"));
        assert!(yaml.contains("target=clashmeta"));
        assert!(yaml.contains("PROCESS-NAME,SunBrowser.exe,Ads"));
        assert!(yaml.contains("PROCESS-NAME,Cursor.exe,AI"));
        assert!(yaml.contains("DST-PORT,22,DIRECT"));
        assert!(yaml.contains("DOMAIN-SUFFIX,openai.com,AI # AI"));
        assert!(!yaml.contains("extended-matching"));
        assert!(yaml.contains("RULE-SET,Google,AI"));
        assert!(yaml.contains("MATCH,Proxy"));
        assert!(yaml.contains("'*.jianying.com': 223.5.5.5"));
        assert!(yaml.contains("nas.local: 192.168.1.5"));
        assert!(yaml.contains("route-exclude-address:"));
        assert!(yaml.contains("100.64.0.0/10"));
    }
}
