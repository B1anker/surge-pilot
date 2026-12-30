use super::super::{OverrideRule, PolicyGroup, RouteExplain, RuleType, split_surge_csv};
use crate::surge::hosts::{Edit as HostEdit, Entry as HostEntry};
use crate::surge::proxies::{LocalProxyEdit, LocalProxyNode};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::net::IpAddr;
use std::path::Path;

pub const RULE_OFF: &str = "# surge-pilot-disabled: ";
pub const HOST_OFF: &str = "# pilot-off: ";

#[derive(Clone, Debug)]
pub enum YamlSlot {
    Fixed(String),
    Editable(u64),
    Insert,
}

#[derive(Clone, Debug)]
pub struct MihomoRuleTemplate {
    pub indent: String,
    pub slots: Vec<YamlSlot>,
    pub baseline: Vec<OverrideRule>,
    /// Line range (start_line_inclusive, end_line_exclusive) of the `rules:` body in the YAML file.
    pub body_range: (usize, usize),
    /// Whether the YAML file originally had a `rules:` header.
    pub has_rules_header: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YamlProvider {
    pub name: String,
    pub is_proxy: bool,
    pub url: Option<String>,
    pub path: Option<String>,
    pub behavior: Option<String>,
    pub format: Option<String>,
    pub interval: Option<u64>,
}

fn strip_yaml_quotes(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn split_yaml_inline_comment(line: &str) -> (&str, String) {
    let mut in_single = false;
    let mut in_double = false;
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'#' if !in_single && !in_double => {
                if i == 0 || bytes[i - 1].is_ascii_whitespace() {
                    let head = line[..i].trim_end();
                    let note = line[i + 1..].trim().to_string();
                    return (head, note);
                }
            }
            _ => {}
        }
    }
    (line.trim_end(), String::new())
}

fn is_top_level_key(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('-') {
        return false;
    }
    if line.starts_with(' ') || line.starts_with('\t') {
        return false;
    }
    trimmed.contains(':')
}

/// Finds the line range `(header_line, body_start, body_end)` of a top-level YAML key.
fn find_top_level_section(lines: &[&str], key: &str) -> Option<(usize, usize, usize)> {
    let header_prefix = format!("{key}:");
    let mut header_idx = None;
    for (idx, line) in lines.iter().enumerate() {
        if !line.starts_with(' ') && !line.starts_with('\t') {
            let trimmed = line.trim();
            if trimmed == header_prefix || trimmed.starts_with(&format!("{header_prefix} ")) {
                header_idx = Some(idx);
                break;
            }
        }
    }
    let start = header_idx?;
    let body_start = start + 1;
    let mut body_end = lines.len();
    for (idx, line) in lines.iter().enumerate().skip(body_start) {
        if is_top_level_key(line) {
            body_end = idx;
            break;
        }
    }
    Some((start, body_start, body_end))
}

fn leading_spaces(line: &str) -> usize {
    line.bytes().take_while(|&b| b == b' ').count()
}

/// Parses a single mihomo rule item line (after `- ` or `# surge-pilot-disabled: - `).
pub fn parse_mihomo_rule_item(raw_item: &str, enabled: bool) -> Option<OverrideRule> {
    let (head, note) = split_yaml_inline_comment(raw_item);
    let cleaned = strip_yaml_quotes(head);
    let parts = split_surge_csv(&cleaned);
    if parts.len() < 3 {
        return None;
    }
    let kw = parts[0].trim().to_ascii_uppercase();
    let rule_type = match kw.as_str() {
        "DOMAIN-SUFFIX" => RuleType::DomainSuffix,
        "DOMAIN" => RuleType::Domain,
        "DOMAIN-KEYWORD" => RuleType::DomainKeyword,
        "PROCESS-NAME" | "PROCESS-PATH" => RuleType::ProcessName,
        _ => return None,
    };
    let value = parts[1].trim().trim_matches('"').trim_matches('\'').to_string();
    let group = parts[2].trim().to_string();
    if value.is_empty() || group.is_empty() {
        return None;
    }
    let extra_flags = if parts.len() > 3 {
        parts[3..]
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(",")
    } else {
        String::new()
    };
    Some(OverrideRule {
        id: 0,
        rule_type,
        value,
        group,
        extra_flags,
        enabled,
        note,
    })
}

/// Sanitizes flags for mihomo (strips Surge-only flags like `extended-matching` / `include-children`).
pub fn sanitize_mihomo_flags(extra_flags: &str) -> String {
    extra_flags
        .split(',')
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && !s.eq_ignore_ascii_case("extended-matching")
                && !s.eq_ignore_ascii_case("include-children")
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Formats an `OverrideRule` as a single YAML list item under `rules:`.
pub fn format_mihomo_rule_line(r: &OverrideRule, indent: &str) -> String {
    let keyword = match r.rule_type {
        RuleType::ProcessName => {
            if r.value.contains('\\') || r.value.contains('/') {
                "PROCESS-PATH"
            } else {
                "PROCESS-NAME"
            }
        }
        other => other.as_surge_keyword(),
    };
    let flags = sanitize_mihomo_flags(&r.extra_flags);
    let mut payload = format!("{keyword},{},{}", r.value, r.group);
    if !flags.is_empty() {
        payload.push(',');
        payload.push_str(&flags);
    }
    // Quote if the rule contains YAML-special characters or spaces/backslashes.
    let needs_quote = payload.contains('\\')
        || payload.contains(':')
        || payload.contains('#')
        || payload.contains('*')
        || payload.contains('\'');
    let formatted_item = if needs_quote {
        let escaped = payload.replace('\'', "''");
        format!("- '{escaped}'")
    } else {
        format!("- {payload}")
    };

    let mut line = String::new();
    line.push_str(indent);
    if !r.enabled {
        line.push_str(RULE_OFF);
    }
    line.push_str(&formatted_item);
    if !r.note.is_empty() {
        line.push_str(" # ");
        line.push_str(r.note.trim());
    }
    line
}

/// Parses the `rules:` section of a mihomo YAML config into a lossless template.
pub fn parse_mihomo_rules_template(yaml_text: &str) -> MihomoRuleTemplate {
    let lines: Vec<&str> = yaml_text.lines().collect();
    let Some((_, body_start, body_end)) = find_top_level_section(&lines, "rules") else {
        return MihomoRuleTemplate {
            indent: "  ".to_string(),
            slots: vec![YamlSlot::Insert],
            baseline: Vec::new(),
            body_range: (lines.len(), lines.len()),
            has_rules_header: false,
        };
    };

    let mut indent = "  ".to_string();
    for line in &lines[body_start..body_end] {
        let trimmed = line.trim_start();
        if trimmed.starts_with("- ") {
            let spaces = leading_spaces(line);
            indent = " ".repeat(spaces);
            break;
        }
    }

    let mut baseline = Vec::new();
    let mut slots = Vec::new();
    let mut insertion: Option<usize> = None;

    for line in &lines[body_start..body_end] {
        let trimmed = line.trim_start();
        let (enabled, after_off) = if let Some(rest) = trimmed.strip_prefix(RULE_OFF) {
            (false, rest.trim_start())
        } else {
            (true, trimmed)
        };

        if let Some(item_body) = after_off.strip_prefix("- ") {
            if let Some(mut rule) = parse_mihomo_rule_item(item_body, enabled) {
                rule.id = baseline.len() as u64 + 1;
                slots.push(YamlSlot::Editable(rule.id));
                baseline.push(rule);
                continue;
            }
            // Non-editable rule line (RULE-SET, GEOIP, MATCH, DST-PORT, AND, etc.)
            let (head, _) = split_yaml_inline_comment(item_body);
            let cleaned = strip_yaml_quotes(head);
            let kw = cleaned
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_uppercase();
            if matches!(kw.as_str(), "DST-PORT" | "DEST-PORT")
                || cleaned.to_ascii_uppercase().starts_with("RULE-SET,LAN,")
                || cleaned.to_ascii_uppercase().starts_with("GEOSITE,PRIVATE,")
                || cleaned.to_ascii_uppercase().starts_with("GEOIP,LAN,")
            {
                insertion = Some(slots.len() + 1);
            }
            if matches!(
                kw.as_str(),
                "MATCH" | "FINAL" | "RULE-SET" | "GEOIP" | "GEOSITE" | "IN-PORT"
            ) && insertion.is_none()
            {
                insertion = Some(slots.len());
            }
        }

        slots.push(YamlSlot::Fixed((*line).to_string()));
    }

    slots.insert(insertion.unwrap_or(slots.len()), YamlSlot::Insert);

    MihomoRuleTemplate {
        indent,
        slots,
        baseline,
        body_range: (body_start, body_end),
        has_rules_header: true,
    }
}

/// Renders the `rules:` lines from the template and current ruleset.
pub fn render_mihomo_rules_body(
    template: &MihomoRuleTemplate,
    baseline_len: usize,
    rules: &[OverrideRule],
    redact: bool,
    live: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut pending = rules.iter().peekable();
    let base = baseline_len as u64;

    for slot in &template.slots {
        let until = match slot {
            YamlSlot::Fixed(s) => {
                if redact && s.contains("://") {
                    out.push(format!("{}# 外部规则源已隐藏", template.indent));
                } else {
                    out.push(s.clone());
                }
                continue;
            }
            YamlSlot::Editable(id) => *id,
            YamlSlot::Insert => 0,
        };

        if until != 0 && !rules.iter().any(|r| r.id == until) {
            continue;
        }

        while let Some(next) = pending.peek() {
            if next.id <= base && next.id != until {
                break;
            }
            let r = pending.next().unwrap();
            if !r.enabled && !live {
                if r.id == until {
                    break;
                }
                continue;
            }
            out.push(format_mihomo_rule_line(r, &template.indent));
            if r.id == until {
                break;
            }
        }
    }

    out
}

/// Replaces the `rules:` section in `yaml_text` losslessly, preserving all other lines.
pub fn splice_mihomo_rules(
    yaml_text: &str,
    template: &MihomoRuleTemplate,
    baseline_len: usize,
    rules: &[OverrideRule],
    live: bool,
) -> String {
    let eol = if yaml_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let lines: Vec<&str> = yaml_text.lines().collect();
    let rendered = render_mihomo_rules_body(template, baseline_len, rules, false, live);

    let mut out: Vec<String> = Vec::with_capacity(lines.len() + rendered.len());
    if template.has_rules_header {
        let (start, end) = template.body_range;
        let start = start.min(lines.len());
        let end = end.min(lines.len());
        out.extend(lines[..start].iter().map(|s| (*s).to_string()));
        out.extend(rendered);
        out.extend(lines[end..].iter().map(|s| (*s).to_string()));
    } else {
        out.extend(lines.iter().map(|s| (*s).to_string()));
        if !out.last().is_some_and(|l| l.is_empty()) {
            out.push(String::new());
        }
        out.push("rules:".to_string());
        out.extend(rendered);
    }

    let mut joined = out.join(eol);
    joined.push_str(eol);
    joined
}

/// Extracts `(external_controller_url, secret)` from a mihomo YAML config.
pub fn extract_controller_info(yaml_text: &str) -> (Option<String>, Option<String>) {
    let mut controller = None;
    let mut secret = None;
    for line in yaml_text.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        let (head, _) = split_yaml_inline_comment(line);
        let trimmed = head.trim();
        if let Some(rest) = trimmed.strip_prefix("external-controller:") {
            let val = strip_yaml_quotes(rest);
            if !val.is_empty() {
                let normalized = if val.starts_with("http://") || val.starts_with("https://") {
                    val
                } else if let Some(port) = val.strip_prefix(':') {
                    format!("http://127.0.0.1:{port}")
                } else if let Some(port) = val.strip_prefix("0.0.0.0:") {
                    format!("http://127.0.0.1:{port}")
                } else {
                    format!("http://{val}")
                };
                controller = Some(normalized);
            }
        } else if let Some(rest) = trimmed.strip_prefix("secret:") {
            let val = strip_yaml_quotes(rest);
            if !val.is_empty() {
                secret = Some(val);
            }
        }
    }
    (controller, secret)
}

/// Offline fallback parser for `proxy-groups:` from YAML when the controller is unreachable.
pub fn extract_proxy_groups(yaml_text: &str) -> Vec<PolicyGroup> {
    let lines: Vec<&str> = yaml_text.lines().collect();
    let Some((_, body_start, body_end)) = find_top_level_section(&lines, "proxy-groups") else {
        return Vec::new();
    };
    let mut groups = Vec::new();
    let mut current: Option<PolicyGroup> = None;
    let mut in_proxies = false;

    for raw in &lines[body_start..body_end] {
        let (head, _) = split_yaml_inline_comment(raw);
        let trimmed = head.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- name:") {
            if let Some(g) = current.take() {
                groups.push(g);
            }
            in_proxies = false;
            let name = strip_yaml_quotes(rest);
            if !name.is_empty() {
                current = Some(PolicyGroup {
                    id: name.clone(),
                    label: name,
                    kind: "select".to_string(),
                    selected_node: String::new(),
                    options: Vec::new(),
                });
            }
            continue;
        }
        let Some(ref mut g) = current else { continue };
        if let Some(rest) = trimmed.strip_prefix("name:") {
            let name = strip_yaml_quotes(rest);
            if !name.is_empty() {
                g.id = name.clone();
                g.label = name;
            }
        } else if let Some(rest) = trimmed.strip_prefix("type:") {
            g.kind = strip_yaml_quotes(rest);
            in_proxies = false;
        } else if let Some(rest) = trimmed.strip_prefix("proxies:") {
            let r = rest.trim();
            if r.starts_with('[') && r.ends_with(']') {
                for item in r[1..r.len() - 1].split(',') {
                    let v = strip_yaml_quotes(item);
                    if !v.is_empty() {
                        g.options.push(v);
                    }
                }
                in_proxies = false;
            } else {
                in_proxies = true;
            }
        } else if in_proxies {
            if let Some(item) = trimmed.strip_prefix("- ") {
                let v = strip_yaml_quotes(item);
                if !v.is_empty() {
                    g.options.push(v);
                }
            } else if trimmed.contains(':') {
                in_proxies = false;
            }
        }
    }
    if let Some(g) = current {
        groups.push(g);
    }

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

/// Extracts `proxy-providers:` and `rule-providers:` definitions from a mihomo YAML config.
pub fn extract_providers(yaml_text: &str) -> Vec<YamlProvider> {
    let lines: Vec<&str> = yaml_text.lines().collect();
    let mut out = Vec::new();

    for (section_key, is_proxy) in [("proxy-providers", true), ("rule-providers", false)] {
        let Some((_, body_start, body_end)) = find_top_level_section(&lines, section_key) else {
            continue;
        };
        let mut entry_indent: Option<usize> = None;
        let mut current: Option<YamlProvider> = None;

        for raw in &lines[body_start..body_end] {
            let (head, _) = split_yaml_inline_comment(raw);
            let trimmed = head.trim();
            if trimmed.is_empty() {
                continue;
            }
            let indent = leading_spaces(raw);
            if entry_indent.is_none() && trimmed.ends_with(':') {
                entry_indent = Some(indent);
            }
            if Some(indent) == entry_indent && trimmed.ends_with(':') {
                if let Some(p) = current.take() {
                    out.push(p);
                }
                let name = strip_yaml_quotes(trimmed.trim_end_matches(':'));
                current = Some(YamlProvider {
                    name,
                    is_proxy,
                    url: None,
                    path: None,
                    behavior: None,
                    format: None,
                    interval: None,
                });
                continue;
            }
            if let Some(ref mut p) = current {
                if let Some((k, v)) = trimmed.split_once(':') {
                    let val = strip_yaml_quotes(v);
                    match k.trim() {
                        "url" if !val.is_empty() => p.url = Some(val),
                        "path" if !val.is_empty() => p.path = Some(val),
                        "behavior" if !val.is_empty() => p.behavior = Some(val),
                        "format" if !val.is_empty() => p.format = Some(val),
                        "interval" => p.interval = val.parse().ok(),
                        _ => {}
                    }
                }
            }
        }
        if let Some(p) = current {
            out.push(p);
        }
    }
    out
}

/// Safely replaces a single remote URL inside `proxy-providers:` while preserving formatting.
pub fn replace_proxy_provider_url(yaml_text: &str, old: &str, new: &str) -> Result<String, String> {
    if !old.starts_with("https://") && !old.starts_with("http://") {
        return Err("只能替换远程订阅".into());
    }
    if new.chars().any(|c| c.is_whitespace() || c.is_control())
        || new.contains(['#', '\\', '…'])
        || !(new.starts_with("https://") || new.starts_with("http://"))
        || !url::Url::parse(new).is_ok_and(|u| u.host_str().is_some())
    {
        return Err("请输入完整的 HTTP 或 HTTPS 订阅链接".into());
    }
    if new == old {
        return Err("新旧订阅链接相同".into());
    }

    let mut in_proxy_providers = false;
    let mut pos = None;
    let mut offset = 0usize;

    for raw in yaml_text.split_inclusive('\n') {
        let trimmed = raw.trim();
        if !raw.starts_with(' ') && !raw.starts_with('\t') && !trimmed.is_empty() && !trimmed.starts_with('#') {
            in_proxy_providers = trimmed == "proxy-providers:" || trimmed.starts_with("proxy-providers: ");
        } else if in_proxy_providers {
            let (head, _) = split_yaml_inline_comment(raw);
            if let Some((k, v)) = head.trim().split_once(':') {
                if k.trim() == "url" {
                    let val = strip_yaml_quotes(v);
                    if val == new {
                        return Err("新链接已在订阅列表中".into());
                    }
                    if val == old {
                        if pos.is_some() {
                            return Err("原链接出现多次，请在配置文件中检查".into());
                        }
                        if let Some(rel) = raw.find(old) {
                            pos = Some(offset + rel);
                        }
                    }
                }
            }
        }
        offset += raw.len();
    }

    let start = pos.ok_or("未找到原订阅链接，请重新读取配置")?;
    let mut next = yaml_text.to_owned();
    next.replace_range(start..start + old.len(), new);
    Ok(next)
}

/// Redacts sensitive URLs, tokens, secrets, and proxy credentials in a mihomo YAML config.
pub fn mask_mihomo_yaml(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    const SECRET_FIELDS: &[&str] = &[
        "secret",
        "password",
        "passwd",
        "uuid",
        "psk",
        "private-key",
        "auth-str",
        "token",
        "obfs-password",
    ];
    let mut out = Vec::new();
    for line in text.lines() {
        let mut s = line.to_string();
        // Mask URL paths/queries while keeping scheme + host.
        if let Some(idx) = s.find("https://").or_else(|| s.find("http://")) {
            let prefix = &s[..idx];
            let tail = &s[idx..];
            let end = tail
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')' | ']'))
                .unwrap_or(tail.len());
            let raw_url = &tail[..end];
            if let Ok(parsed) = url::Url::parse(raw_url) {
                if parsed.query().is_some() || parsed.path().len() > 1 {
                    let masked = format!("{}/…", parsed.origin().ascii_serialization());
                    s = format!("{prefix}{masked}{}", &tail[end..]);
                }
            }
        }
        // Mask YAML `key: value` secrets (both line-level and inline flow maps `{..., password: xxx, ...}`).
        let trimmed = s.trim_start();
        if !trimmed.starts_with('#') {
            if let Some((k, v)) = trimmed.split_once(':') {
                let key_clean = k.trim().trim_start_matches("- ").trim();
                if SECRET_FIELDS
                    .iter()
                    .any(|sf| sf.eq_ignore_ascii_case(key_clean))
                    && !v.trim().is_empty()
                {
                    let indent_len = s.len() - trimmed.len();
                    let colon_pos = indent_len + k.len() + 1;
                    s = format!("{} [已隐藏]", &s[..colon_pos]);
                }
            }
            for key in SECRET_FIELDS {
                let needle = format!("{key}:");
                let lower = s.to_ascii_lowercase();
                if let Some(pos) = lower.find(&needle) {
                    // Only redact inline occurrences inside flow objects `{...}`
                    if pos > 0 && s.contains('{') {
                        let val_start = pos + needle.len();
                        let rest = &s[val_start..];
                        let val_end = rest.find([',', '}']).unwrap_or(rest.len());
                        if !rest[..val_end].trim().is_empty() && rest[..val_end].trim() != "[已隐藏]" {
                            s.replace_range(val_start..val_start + val_end, " [已隐藏]");
                        }
                    }
                }
            }
        }
        out.push(s);
    }
    let mut joined = out.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

fn clean_section_header(line: &str) -> Option<String> {
    let body = line.strip_prefix('#')?.trim();
    if body.is_empty()
        || body.starts_with("===")
        || body.starts_with("---")
        || body.starts_with("pilot-off:")
        || body.starts_with('!')
    {
        return None;
    }
    Some(body.to_string())
}

fn parse_yaml_kv_line(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let mut in_single = false;
    let mut in_double = false;
    let bytes = trimmed.as_bytes();
    let mut colon = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b':' if !in_single && !in_double => {
                if i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace() {
                    colon = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let idx = colon?;
    let key = strip_yaml_quotes(&trimmed[..idx]);
    let (val_head, _) = split_yaml_inline_comment(&trimmed[idx + 1..]);
    let val_raw = val_head.trim();
    if key.is_empty() || val_raw.is_empty() {
        return None;
    }
    let value = if val_raw.starts_with('[') && val_raw.ends_with(']') {
        val_raw[1..val_raw.len() - 1]
            .split(',')
            .next()
            .map(strip_yaml_quotes)
            .unwrap_or_default()
    } else {
        strip_yaml_quotes(val_raw)
    };
    if value.is_empty() {
        return None;
    }
    Some((key, value))
}

fn find_nameserver_policy_range(lines: &[&str]) -> Option<(usize, usize, usize, usize)> {
    let (_, dns_start, dns_end) = find_top_level_section(lines, "dns")?;
    let mut header = None;
    let mut header_indent = 2usize;
    for (idx, line) in lines.iter().enumerate().take(dns_end).skip(dns_start) {
        let trimmed = line.trim();
        if trimmed == "nameserver-policy:" || trimmed.starts_with("nameserver-policy: ") {
            header = Some(idx);
            header_indent = leading_spaces(line);
            break;
        }
    }
    let h = header?;
    let body_start = h + 1;
    let mut body_end = dns_end;
    for (idx, line) in lines.iter().enumerate().take(dns_end).skip(body_start) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if leading_spaces(line) <= header_indent {
            body_end = idx;
            break;
        }
    }
    Some((h, body_start, body_end, header_indent))
}

/// Parses both `dns.nameserver-policy:` (as `server:<ip>`) and `hosts:` (as `<ip>`)
/// from a mihomo YAML config into `HostEntry` records with line-index identity.
pub fn parse_mihomo_hosts(yaml_text: &str) -> Vec<HostEntry> {
    let lines: Vec<&str> = yaml_text.lines().collect();
    let mut entries = Vec::new();

    if let Some((_, body_start, body_end, _)) = find_nameserver_policy_range(&lines) {
        let mut current_section: Option<String> = None;
        for (idx, raw) in lines.iter().enumerate().take(body_end).skip(body_start) {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                current_section = None;
                continue;
            }
            let disabled = trimmed.starts_with(HOST_OFF);
            if !disabled && trimmed.starts_with('#') {
                if let Some(sec) = clean_section_header(trimmed) {
                    current_section = Some(sec);
                } else if trimmed.contains("===") {
                    current_section = None;
                }
                continue;
            }
            let body = trimmed.strip_prefix(HOST_OFF).unwrap_or(trimmed);
            let Some((k, v)) = parse_yaml_kv_line(body) else {
                continue;
            };
            let target = if v.starts_with("server:") {
                v
            } else {
                format!("server:{v}")
            };
            entries.push(HostEntry {
                index: idx,
                name: k,
                target,
                enabled: !disabled,
                remote: false,
                section: current_section.clone(),
            });
        }
    }

    if let Some((_, body_start, body_end)) = find_top_level_section(&lines, "hosts") {
        let mut current_section: Option<String> = None;
        for (idx, raw) in lines.iter().enumerate().take(body_end).skip(body_start) {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                current_section = None;
                continue;
            }
            let disabled = trimmed.starts_with(HOST_OFF);
            if !disabled && trimmed.starts_with('#') {
                if let Some(sec) = clean_section_header(trimmed) {
                    current_section = Some(sec);
                } else if trimmed.contains("===") {
                    current_section = None;
                }
                continue;
            }
            let body = trimmed.strip_prefix(HOST_OFF).unwrap_or(trimmed);
            let Some((k, v)) = parse_yaml_kv_line(body) else {
                continue;
            };
            entries.push(HostEntry {
                index: idx,
                name: k,
                target: v,
                enabled: !disabled,
                remote: false,
                section: current_section.clone(),
            });
        }
    }

    entries
}

fn validate_host_domain(name: &str) -> Result<String, String> {
    let s = name.trim().to_ascii_lowercase();
    let bare = s.strip_prefix("*.").unwrap_or(&s);
    if !bare.contains('.')
        || bare.len() > 253
        || bare.parse::<IpAddr>().is_ok()
        || bare.split('.').any(|l| {
            l.is_empty()
                || l.len() > 63
                || l.starts_with('-')
                || l.ends_with('-')
                || !l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Err("请输入完整域名，可用 *.example.com".into());
    }
    Ok(s)
}

fn format_yaml_host_line(indent: &str, name: &str, value: &str, enabled: bool) -> String {
    let key = if name.contains('*') || name.contains(':') {
        format!("'{name}'")
    } else {
        name.to_string()
    };
    let val = if value.contains(':') || value.contains('/') {
        format!("'{value}'")
    } else {
        value.to_string()
    };
    if enabled {
        format!("{indent}{key}: {val}")
    } else {
        format!("{indent}{HOST_OFF}{key}: {val}")
    }
}

/// Applies a `HostEdit` (`Set`, `Enable`, `Remove`) losslessly to a mihomo YAML config.
pub fn edit_mihomo_hosts(
    yaml_text: &str,
    entries: &[HostEntry],
    ids: &BTreeSet<usize>,
    edit: HostEdit,
) -> Result<String, String> {
    let eol = if yaml_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = yaml_text.lines().map(String::from).collect();

    let (is_dns_server, clean_value) = if let HostEdit::Set(_, raw) = &edit {
        let is_srv = raw.starts_with("server:");
        let ip_raw = raw.strip_prefix("server:").unwrap_or(raw);
        let ip = ip_raw
            .parse::<IpAddr>()
            .map_err(|_| "请输入有效 DNS 或固定 IP 地址")?;
        if ip.is_unspecified() || raw == "server:100.100.100.100" {
            return Err("请检查地址，MagicDNS 已单独保护".into());
        }
        (is_srv, ip.to_string())
    } else {
        (false, String::new())
    };

    if ids.is_empty() {
        let HostEdit::Set(raw_name, _) = edit else {
            return Err("请先选择本地规则".into());
        };
        let name = validate_host_domain(&raw_name)?;
        if name.ends_with(".ts.net") || entries.iter().any(|e| e.name.eq_ignore_ascii_case(&name)) {
            return Err("已有同名记录或受保护域名".into());
        }

        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        if is_dns_server {
            if let Some((_, body_start, body_end, header_indent)) =
                find_nameserver_policy_range(&refs)
            {
                let item_indent = " ".repeat(header_indent + 2);
                let new_line = format_yaml_host_line(&item_indent, &name, &clean_value, true);
                // Insert right after the last non-empty line inside nameserver-policy
                let mut pos = body_end;
                while pos > body_start && lines[pos - 1].trim().is_empty() {
                    pos -= 1;
                }
                lines.insert(pos, new_line);
            } else if let Some((_, dns_start, dns_end)) = find_top_level_section(&refs, "dns") {
                let mut pos = dns_end;
                while pos > dns_start && lines[pos - 1].trim().is_empty() {
                    pos -= 1;
                }
                lines.insert(pos, "  nameserver-policy:".to_string());
                lines.insert(
                    pos + 1,
                    format_yaml_host_line("    ", &name, &clean_value, true),
                );
            } else {
                if !lines.last().is_some_and(|l| l.is_empty()) {
                    lines.push(String::new());
                }
                lines.push("dns:".to_string());
                lines.push("  nameserver-policy:".to_string());
                lines.push(format_yaml_host_line("    ", &name, &clean_value, true));
            }
        } else if let Some((_, body_start, body_end)) = find_top_level_section(&refs, "hosts") {
            let new_line = format_yaml_host_line("  ", &name, &clean_value, true);
            let mut pos = body_end;
            while pos > body_start && lines[pos - 1].trim().is_empty() {
                pos -= 1;
            }
            lines.insert(pos, new_line);
        } else {
            if !lines.last().is_some_and(|l| l.is_empty()) {
                lines.push(String::new());
            }
            lines.push("hosts:".to_string());
            lines.push(format_yaml_host_line("  ", &name, &clean_value, true));
        }
    } else {
        let mut selected = Vec::new();
        for &id in ids {
            let Some(e) = entries.iter().find(|e| !e.remote && e.index == id) else {
                return Err("包含只读或不存在的条目".into());
            };
            if e.protected() {
                return Err("受保护的 MagicDNS 记录不能修改".into());
            }
            selected.push(e);
        }
        match edit {
            HostEdit::Set(raw_name, _) => {
                if selected.len() == 1 && !raw_name.trim().is_empty() {
                    let e = selected[0];
                    let name = validate_host_domain(&raw_name)?;
                    if name.ends_with(".ts.net")
                        || entries
                            .iter()
                            .any(|o| o.index != e.index && o.name.eq_ignore_ascii_case(&name))
                    {
                        return Err("已有同名记录或受保护域名".into());
                    }
                    let was_dns = e.target.starts_with("server:");
                    if was_dns == is_dns_server {
                        let indent = " ".repeat(leading_spaces(&lines[e.index]));
                        lines[e.index] =
                            format_yaml_host_line(&indent, &name, &clean_value, e.enabled);
                    } else {
                        // Moving between dns.nameserver-policy and hosts: remove old, insert new.
                        lines.remove(e.index);
                        let intermediate = lines.join(eol) + eol;
                        let updated_entries = parse_mihomo_hosts(&intermediate);
                        let raw_target = if is_dns_server {
                            format!("server:{clean_value}")
                        } else {
                            clean_value
                        };
                        return edit_mihomo_hosts(
                            &intermediate,
                            &updated_entries,
                            &BTreeSet::new(),
                            HostEdit::Set(name, raw_target),
                        );
                    }
                } else {
                    for e in selected {
                        let indent = " ".repeat(leading_spaces(&lines[e.index]));
                        lines[e.index] =
                            format_yaml_host_line(&indent, &e.name, &clean_value, e.enabled);
                    }
                }
            }
            HostEdit::Enable(on) => {
                for e in selected {
                    let indent = " ".repeat(leading_spaces(&lines[e.index]));
                    let val = e.target.strip_prefix("server:").unwrap_or(&e.target);
                    lines[e.index] = format_yaml_host_line(&indent, &e.name, val, on);
                }
            }
            HostEdit::Remove => {
                let mut sorted: Vec<usize> = selected.iter().map(|e| e.index).collect();
                sorted.sort_unstable_by(|a, b| b.cmp(a));
                for idx in sorted {
                    if idx < lines.len() {
                        lines.remove(idx);
                    }
                }
            }
        }
    }

    let mut out = lines.join(eol);
    out.push_str(eol);
    Ok(out)
}

fn quote_yaml_scalar(raw: &str) -> String {
    if raw.contains([':', '#', '\'', '"', ',', '[', ']', '{', '}', ' ']) {
        format!("'{}'", raw.replace('\'', "''"))
    } else {
        raw.to_string()
    }
}

/// Appends a new `select` policy group to `proxy-groups:` bound to a `proxy-provider`
/// (or `include-all-proxies: true` when no provider name is given), preserving all other YAML lines.
pub fn append_mihomo_select_group(
    yaml_text: &str,
    group_name: &str,
    provider_name: Option<&str>,
) -> Result<String, String> {
    let name = group_name.trim();
    if name.is_empty()
        || name != group_name
        || name.contains([',', '#', '\r', '\n', '[', ']', ':'])
    {
        return Err("策略组名称无效（不能包含 : , # [ ] 或首尾空格）".into());
    }
    let existing = extract_proxy_groups(yaml_text);
    if existing.iter().any(|g| g.id.eq_ignore_ascii_case(name)) {
        return Err(format!("已存在同名策略组「{name}」"));
    }

    let eol = if yaml_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = yaml_text.lines().map(String::from).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();

    let (insert_pos, indent) = if let Some((_, body_start, body_end)) =
        find_top_level_section(&refs, "proxy-groups")
    {
        let mut ind = "  ".to_string();
        for line in &refs[body_start..body_end] {
            if line.trim_start().starts_with("- ") {
                ind = " ".repeat(leading_spaces(line));
                break;
            }
        }
        let mut pos = body_end;
        while pos > body_start && lines[pos - 1].trim().is_empty() {
            pos -= 1;
        }
        (pos, ind)
    } else {
        if !lines.last().is_some_and(|l| l.is_empty()) {
            lines.push(String::new());
        }
        lines.push("proxy-groups:".to_string());
        (lines.len(), "  ".to_string())
    };

    let qname = quote_yaml_scalar(name);
    let mut block = vec![
        format!("{indent}- name: {qname}"),
        format!("{indent}  type: select"),
    ];
    if let Some(prov) = provider_name.map(str::trim).filter(|s| !s.is_empty()) {
        block.push(format!("{indent}  use:"));
        block.push(format!("{indent}    - {}", quote_yaml_scalar(prov)));
    } else {
        block.push(format!("{indent}  include-all-proxies: true"));
    }

    for (offset, line) in block.into_iter().enumerate() {
        lines.insert(insert_pos + offset, line);
    }

    let mut out = lines.join(eol);
    out.push_str(eol);
    Ok(out)
}

// ============================================================================
// Mihomo Local Static Proxies (`proxies:`), Fallback Promotion & Group Sources
// ============================================================================

/// Returns `(start_line, end_line_exclusive, item_indent)` for each top-level list item (`- ...`)
/// inside a YAML sequence section (`proxies:` or `proxy-groups:`).
fn find_yaml_seq_items(lines: &[&str], body_start: usize, body_end: usize) -> Vec<(usize, usize, usize)> {
    let mut seq_indent: Option<usize> = None;
    let mut starts: Vec<(usize, usize)> = Vec::new();

    for (idx, line) in lines.iter().enumerate().take(body_end).skip(body_start) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = leading_spaces(line);
        if seq_indent.is_none() && (trimmed == "-" || trimmed.starts_with("- ")) {
            seq_indent = Some(indent);
        }
        if Some(indent) == seq_indent && (trimmed == "-" || trimmed.starts_with("- ")) {
            starts.push((idx, indent));
        }
    }

    let mut ranges = Vec::with_capacity(starts.len());
    for i in 0..starts.len() {
        let (start, indent) = starts[i];
        let mut end = if i + 1 < starts.len() {
            starts[i + 1].0
        } else {
            body_end
        };
        while end > start + 1 && lines[end - 1].trim().is_empty() {
            end -= 1;
        }
        ranges.push((start, end, indent));
    }
    ranges
}

/// Splits a YAML flow mapping body (without outer `{` and `}`) into `(key, raw_value)` pairs,
/// respecting quoted strings and nested `{...}` / `[...]`.
fn split_yaml_flow_pairs(inner: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth_brace = 0i32;
    let mut depth_bracket = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    let push_pair = |segment: &str, out: &mut Vec<(String, String)>| {
        let t = segment.trim();
        if t.is_empty() {
            return;
        }
        if let Some((k, v)) = t.split_once(':') {
            let key = strip_yaml_quotes(k);
            let val = v.trim().to_string();
            if !key.is_empty() {
                out.push((key, val));
            }
        }
    };

    for ch in inner.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => {
                cur.push(ch);
                escaped = true;
            }
            '\'' if !in_double => {
                in_single = !in_single;
                cur.push(ch);
            }
            '"' if !in_single => {
                in_double = !in_double;
                cur.push(ch);
            }
            '{' if !in_single && !in_double => {
                depth_brace += 1;
                cur.push(ch);
            }
            '}' if !in_single && !in_double => {
                depth_brace -= 1;
                cur.push(ch);
            }
            '[' if !in_single && !in_double => {
                depth_bracket += 1;
                cur.push(ch);
            }
            ']' if !in_single && !in_double => {
                depth_bracket -= 1;
                cur.push(ch);
            }
            ',' if !in_single && !in_double && depth_brace == 0 && depth_bracket == 0 => {
                push_pair(&cur, &mut out);
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    push_pair(&cur, &mut out);
    out
}

/// Collapses a nested YAML block (e.g. `ws-opts:` / `plugin-opts:` children) into a valid inline flow map `{...}` or list `[...]`.
fn collapse_nested_yaml_block(lines: &[&str]) -> String {
    let non_empty: Vec<&str> = lines
        .iter()
        .map(|l| split_yaml_inline_comment(l).0)
        .filter(|l| !l.trim().is_empty())
        .collect();
    if non_empty.is_empty() {
        return String::new();
    }
    let base_indent = leading_spaces(non_empty[0]);
    if non_empty[0].trim_start().starts_with("- ") {
        let items: Vec<String> = non_empty
            .iter()
            .filter_map(|l| l.trim().strip_prefix("- ").map(|v| v.trim().to_string()))
            .collect();
        return format!("[{}]", items.join(", "));
    }

    let mut pairs = Vec::new();
    let mut i = 0;
    while i < non_empty.len() {
        let line = non_empty[i];
        if leading_spaces(line) != base_indent {
            i += 1;
            continue;
        }
        let trimmed = line.trim();
        if let Some((k, rest)) = trimmed.split_once(':') {
            let key = strip_yaml_quotes(k);
            let val = rest.trim();
            if val.is_empty() {
                let mut j = i + 1;
                while j < non_empty.len() && leading_spaces(non_empty[j]) > base_indent {
                    j += 1;
                }
                let child = collapse_nested_yaml_block(&non_empty[i + 1..j]);
                if !child.is_empty() {
                    pairs.push(format!("{key}: {child}"));
                }
                i = j;
                continue;
            } else {
                pairs.push(format!("{key}: {val}"));
            }
        }
        i += 1;
    }
    format!("{{{}}}", pairs.join(", "))
}

fn parse_mihomo_proxy_item(lines: &[&str], start: usize, end: usize) -> Option<LocalProxyNode> {
    let first_head = split_yaml_inline_comment(lines[start]).0.trim();
    let after_dash = first_head.strip_prefix('-')?.trim();

    let mut name = String::new();
    let mut protocol = String::new();
    let mut server = String::new();
    let mut port: u16 = 0;
    let mut extra_params: Vec<String> = Vec::new();

    if after_dash.starts_with('{') && after_dash.ends_with('}') {
        let inner = &after_dash[1..after_dash.len() - 1];
        for (k, raw_v) in split_yaml_flow_pairs(inner) {
            let kl = k.to_ascii_lowercase();
            let unq = strip_yaml_quotes(&raw_v);
            match kl.as_str() {
                "name" => name = unq,
                "type" => protocol = unq.to_ascii_lowercase(),
                "server" => server = unq,
                "port" => port = unq.parse().unwrap_or(0),
                _ => extra_params.push(format!("{k}={raw_v}")),
            }
        }
    } else {
        // Multi-line YAML mapping item.
        let dash_col = leading_spaces(lines[start]);
        let prop_indent = if !after_dash.is_empty() {
            dash_col + 2
        } else {
            (start + 1..end)
                .find_map(|i| {
                    let t = lines[i].trim();
                    (!t.is_empty() && !t.starts_with('#')).then(|| leading_spaces(lines[i]))
                })
                .unwrap_or(dash_col + 2)
        };

        let mut i = start;
        while i < end {
            let raw = split_yaml_inline_comment(lines[i]).0;
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                i += 1;
                continue;
            }
            let (is_prop_level, body) = if i == start {
                if after_dash.is_empty() {
                    i += 1;
                    continue;
                }
                (true, after_dash)
            } else {
                (leading_spaces(raw) == prop_indent, trimmed)
            };
            if !is_prop_level {
                i += 1;
                continue;
            }
            if let Some((k, rest)) = body.split_once(':') {
                let key = strip_yaml_quotes(k);
                let kl = key.to_ascii_lowercase();
                let val_trimmed = rest.trim();
                let raw_val = if val_trimmed.is_empty() {
                    let mut j = i + 1;
                    while j < end {
                        let jt = lines[j].trim();
                        if !jt.is_empty() && !jt.starts_with('#') && leading_spaces(lines[j]) <= prop_indent {
                            break;
                        }
                        j += 1;
                    }
                    let collapsed = collapse_nested_yaml_block(&lines[i + 1..j]);
                    i = j;
                    collapsed
                } else {
                    i += 1;
                    val_trimmed.to_string()
                };
                let unq = strip_yaml_quotes(&raw_val);
                match kl.as_str() {
                    "name" => name = unq,
                    "type" => protocol = unq.to_ascii_lowercase(),
                    "server" => server = unq,
                    "port" => port = unq.parse().unwrap_or(0),
                    _ if !raw_val.is_empty() => extra_params.push(format!("{key}={raw_val}")),
                    _ => {}
                }
            } else {
                i += 1;
            }
        }
    }

    if name.is_empty() || protocol.is_empty() || server.is_empty() || port == 0 {
        return None;
    }
    Some(LocalProxyNode {
        name,
        protocol,
        server,
        port,
        params: extra_params.join(", "),
        line_index: start,
    })
}

/// Parses static proxy entries declared directly inside the YAML `proxies:` section.
pub fn parse_mihomo_local_proxies(yaml_text: &str) -> Vec<LocalProxyNode> {
    let lines: Vec<&str> = yaml_text.lines().collect();
    let Some((_, body_start, body_end)) = find_top_level_section(&lines, "proxies") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (start, end, _) in find_yaml_seq_items(&lines, body_start, body_end) {
        if let Some(node) = parse_mihomo_proxy_item(&lines, start, end) {
            out.push(node);
        }
    }
    out
}

fn validate_mihomo_proxy_edit(edit: &LocalProxyEdit) -> Result<(String, String, String, u16), String> {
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
        return Err("协议类型无效，例如 ss、trojan、vmess、vless、socks5、http、hysteria2".into());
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

fn split_param_entries(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth_brace = 0i32;
    let mut depth_bracket = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    let push_one = |seg: &str, out: &mut Vec<(String, String)>| {
        let t = seg.trim();
        if t.is_empty() {
            return;
        }
        // Accept `key=value` (primary) or `key: value` when `=` is absent before `:`.
        let split = match (t.find('='), t.find(':')) {
            (Some(eq), Some(col)) if eq < col => Some((&t[..eq], &t[eq + 1..])),
            (Some(eq), None) => Some((&t[..eq], &t[eq + 1..])),
            (_, Some(col)) => Some((&t[..col], &t[col + 1..])),
            _ => None,
        };
        if let Some((k, v)) = split {
            let mut key = strip_yaml_quotes(k);
            // Gently map common Surge parameter aliases to mihomo keys if typed by user.
            if key.eq_ignore_ascii_case("encrypt-method") {
                key = "cipher".to_string();
            } else if key.eq_ignore_ascii_case("udp-relay") {
                key = "udp".to_string();
            }
            let val = v.trim().to_string();
            if !key.is_empty()
                && !val.is_empty()
                && !matches!(
                    key.to_ascii_lowercase().as_str(),
                    "name" | "type" | "server" | "port"
                )
            {
                out.push((key, val));
            }
        }
    };

    for ch in raw.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => {
                cur.push(ch);
                escaped = true;
            }
            '\'' if !in_double => {
                in_single = !in_single;
                cur.push(ch);
            }
            '"' if !in_single => {
                in_double = !in_double;
                cur.push(ch);
            }
            '{' if !in_single && !in_double => {
                depth_brace += 1;
                cur.push(ch);
            }
            '}' if !in_single && !in_double => {
                depth_brace -= 1;
                cur.push(ch);
            }
            '[' if !in_single && !in_double => {
                depth_bracket += 1;
                cur.push(ch);
            }
            ']' if !in_single && !in_double => {
                depth_bracket -= 1;
                cur.push(ch);
            }
            ',' if !in_single && !in_double && depth_brace == 0 && depth_bracket == 0 => {
                push_one(&cur, &mut out);
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    push_one(&cur, &mut out);
    out
}

fn format_yaml_param_value(raw: &str) -> String {
    let t = raw.trim();
    if (t.starts_with('{') && t.ends_with('}'))
        || (t.starts_with('[') && t.ends_with(']'))
        || (t.starts_with('"') && t.ends_with('"'))
        || (t.starts_with('\'') && t.ends_with('\''))
        || matches!(t, "true" | "false" | "null")
        || t.parse::<i64>().is_ok()
    {
        t.to_string()
    } else {
        quote_yaml_scalar(t)
    }
}

fn format_mihomo_proxy_block(
    indent: &str,
    name: &str,
    protocol: &str,
    server: &str,
    port: u16,
    params: &str,
) -> Vec<String> {
    let mut block = vec![
        format!("{indent}- name: {}", quote_yaml_scalar(name)),
        format!("{indent}  type: {}", quote_yaml_scalar(protocol)),
        format!("{indent}  server: {}", quote_yaml_scalar(server)),
        format!("{indent}  port: {port}"),
    ];
    for (k, v) in split_param_entries(params) {
        block.push(format!("{indent}  {k}: {}", format_yaml_param_value(&v)));
    }
    block
}

fn patch_mihomo_proxy_in_place(
    item_lines: &[String],
    name: &str,
    protocol: &str,
    server: &str,
    port: u16,
) -> Vec<String> {
    if item_lines.is_empty() {
        return Vec::new();
    }
    let first_line = &item_lines[0];
    let (head, comment) = split_yaml_inline_comment(first_line);
    let trimmed_head = head.trim();
    if let Some(after_dash) = trimmed_head.strip_prefix('-') {
        let after_trimmed = after_dash.trim();
        if after_trimmed.starts_with('{') && after_trimmed.ends_with('}') {
            let indent = " ".repeat(leading_spaces(first_line));
            let inner = &after_trimmed[1..after_trimmed.len() - 1];
            let mut pairs = split_yaml_flow_pairs(inner);
            let mut set_key = |target_k: &str, new_val: String| {
                if let Some((_, v)) = pairs
                    .iter_mut()
                    .find(|(k, _)| k.eq_ignore_ascii_case(target_k))
                {
                    *v = new_val;
                } else {
                    pairs.push((target_k.to_string(), new_val));
                }
            };
            set_key("name", quote_yaml_scalar(name));
            set_key("type", quote_yaml_scalar(protocol));
            set_key("server", quote_yaml_scalar(server));
            set_key("port", port.to_string());
            let body: Vec<String> = pairs.into_iter().map(|(k, v)| format!("{k}: {v}")).collect();
            let mut rebuilt = format!("{indent}- {{{}}}", body.join(", "));
            if !comment.is_empty() {
                rebuilt.push_str(" # ");
                rebuilt.push_str(&comment);
            }
            return vec![rebuilt];
        }
    }

    // Multi-line block: update name/type/server/port at item property indent, keeping everything else intact.
    let dash_col = leading_spaces(first_line);
    let after_dash = trimmed_head.strip_prefix('-').unwrap_or("").trim();
    let prop_indent = if !after_dash.is_empty() {
        dash_col + 2
    } else {
        item_lines
            .iter()
            .skip(1)
            .find_map(|l| {
                let t = l.trim();
                (!t.is_empty() && !t.starts_with('#')).then(|| leading_spaces(l))
            })
            .unwrap_or(dash_col + 2)
    };

    let mut out = item_lines.to_vec();
    let mut seen_name = false;
    let mut seen_type = false;
    let mut seen_server = false;
    let mut seen_port = false;

    for (idx, line) in out.iter_mut().enumerate() {
        let (h, c) = split_yaml_inline_comment(line);
        let t = h.trim();
        if t.is_empty() {
            continue;
        }
        let (is_prop, prefix, body) = if idx == 0 {
            let Some(rest) = t.strip_prefix('-') else {
                continue;
            };
            let rest_t = rest.trim();
            if rest_t.is_empty() {
                continue;
            }
            let pref = format!("{}- ", " ".repeat(dash_col));
            (true, pref, rest_t)
        } else {
            (
                leading_spaces(h) == prop_indent,
                " ".repeat(prop_indent),
                t,
            )
        };
        if !is_prop {
            continue;
        }
        let Some((k, _)) = body.split_once(':') else {
            continue;
        };
        let key = strip_yaml_quotes(k);
        let replacement = match key.to_ascii_lowercase().as_str() {
            "name" => {
                seen_name = true;
                Some(format!("{prefix}name: {}", quote_yaml_scalar(name)))
            }
            "type" => {
                seen_type = true;
                Some(format!("{prefix}type: {}", quote_yaml_scalar(protocol)))
            }
            "server" => {
                seen_server = true;
                Some(format!("{prefix}server: {}", quote_yaml_scalar(server)))
            }
            "port" => {
                seen_port = true;
                Some(format!("{prefix}port: {port}"))
            }
            _ => None,
        };
        if let Some(mut new_line) = replacement {
            if !c.is_empty() {
                new_line.push_str(" # ");
                new_line.push_str(&c);
            }
            *line = new_line;
        }
    }

    let pfx = " ".repeat(prop_indent);
    if !seen_name {
        out.push(format!("{pfx}name: {}", quote_yaml_scalar(name)));
    }
    if !seen_type {
        out.push(format!("{pfx}type: {}", quote_yaml_scalar(protocol)));
    }
    if !seen_server {
        out.push(format!("{pfx}server: {}", quote_yaml_scalar(server)));
    }
    if !seen_port {
        out.push(format!("{pfx}port: {port}"));
    }
    out
}

/// Inserts a new static proxy or updates an existing one in mihomo's `proxies:` YAML section.
/// When editing with `edit.params == None`, updates `name`/`type`/`server`/`port` in-place
/// and preserves all remaining YAML keys, nested blocks, and comments losslessly.
pub fn upsert_mihomo_local_proxy(
    yaml_text: &str,
    old_name: Option<&str>,
    edit: &LocalProxyEdit,
) -> Result<String, String> {
    let (name, protocol, server, port) = validate_mihomo_proxy_edit(edit)?;
    let existing = parse_mihomo_local_proxies(yaml_text);

    if existing.iter().any(|n| {
        n.name.eq_ignore_ascii_case(&name)
            && old_name.is_none_or(|old| !n.name.eq_ignore_ascii_case(old))
    }) {
        return Err(format!("已存在同名本地节点「{name}」"));
    }

    let eol = if yaml_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = yaml_text.lines().map(String::from).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();

    if let Some(target_old) = old_name {
        let (_, body_start, body_end) =
            find_top_level_section(&refs, "proxies").ok_or("配置中找不到 proxies: 段")?;
        let ranges = find_yaml_seq_items(&refs, body_start, body_end);
        let found = ranges.into_iter().find(|(s, e, _)| {
            parse_mihomo_proxy_item(&refs, *s, *e)
                .is_some_and(|n| n.name.eq_ignore_ascii_case(target_old))
        });
        let Some((start, end, indent_len)) = found else {
            return Err(format!("未找到本地静态节点「{target_old}」"));
        };
        let replacement = match &edit.params {
            None => patch_mihomo_proxy_in_place(&lines[start..end], &name, &protocol, &server, port),
            Some(p) => {
                let indent = " ".repeat(indent_len);
                format_mihomo_proxy_block(&indent, &name, &protocol, &server, port, p)
            }
        };
        lines.splice(start..end, replacement);
    } else {
        let params = edit.params.as_deref().unwrap_or("");
        if let Some((_, body_start, body_end)) = find_top_level_section(&refs, "proxies") {
            let mut indent_len = 2usize;
            for line in &refs[body_start..body_end] {
                if line.trim_start().starts_with("- ") {
                    indent_len = leading_spaces(line);
                    break;
                }
            }
            let mut insert_pos = body_end;
            while insert_pos > body_start && lines[insert_pos - 1].trim().is_empty() {
                insert_pos -= 1;
            }
            let indent = " ".repeat(indent_len);
            let block = format_mihomo_proxy_block(&indent, &name, &protocol, &server, port, params);
            for (offset, l) in block.into_iter().enumerate() {
                lines.insert(insert_pos + offset, l);
            }
        } else {
            // Insert a new `proxies:` section cleanly right before `proxy-groups:` (or at end).
            let insert_pos = find_top_level_section(&refs, "proxy-groups")
                .map(|(h, _, _)| h)
                .unwrap_or(lines.len());
            let mut block = vec!["proxies:".to_string()];
            block.extend(format_mihomo_proxy_block(
                "  ", &name, &protocol, &server, port, params,
            ));
            block.push(String::new());
            for (offset, l) in block.into_iter().enumerate() {
                lines.insert(insert_pos + offset, l);
            }
        }
    }

    let mut out = lines.join(eol);
    out.push_str(eol);
    Ok(out)
}

/// Deletes a local static proxy entry from mihomo's `proxies:` YAML section.
pub fn delete_mihomo_local_proxy(yaml_text: &str, name: &str) -> Result<String, String> {
    let eol = if yaml_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = yaml_text.lines().map(String::from).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (_, body_start, body_end) =
        find_top_level_section(&refs, "proxies").ok_or("配置中找不到 proxies: 段")?;
    let found = find_yaml_seq_items(&refs, body_start, body_end)
        .into_iter()
        .find(|(s, e, _)| {
            parse_mihomo_proxy_item(&refs, *s, *e)
                .is_some_and(|n| n.name.eq_ignore_ascii_case(name))
        });
    let Some((start, end, _)) = found else {
        return Err(format!("未找到本地静态节点「{name}」"));
    };
    lines.drain(start..end);
    let mut out = lines.join(eol);
    out.push_str(eol);
    Ok(out)
}

fn find_mihomo_group_item(
    lines: &[&str],
    group_name: &str,
) -> Option<(usize, usize, usize, String)> {
    let (_, body_start, body_end) = find_top_level_section(lines, "proxy-groups")?;
    for (start, end, indent) in find_yaml_seq_items(lines, body_start, body_end) {
        let mut name = String::new();
        let mut kind = String::new();
        for line in &lines[start..end] {
            let trimmed = split_yaml_inline_comment(line).0.trim();
            let body = trimmed.strip_prefix("- ").unwrap_or(trimmed);
            if let Some(rest) = body.strip_prefix("name:") {
                if name.is_empty() {
                    name = strip_yaml_quotes(rest);
                }
            } else if let Some(rest) = body.strip_prefix("type:") {
                if kind.is_empty() {
                    kind = strip_yaml_quotes(rest);
                }
            }
        }
        if name == group_name {
            return Some((start, end, indent, kind));
        }
    }
    None
}

/// Promotes `member_name` to the first slot of a mihomo policy group's `proxies:` list
/// (supporting both inline `[A, B]` and multi-line `- A` lists).
pub fn promote_mihomo_group_member(
    yaml_text: &str,
    group_name: &str,
    member_name: &str,
) -> Result<String, String> {
    let eol = if yaml_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = yaml_text.lines().map(String::from).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let Some((start, end, _, _)) = find_mihomo_group_item(&refs, group_name) else {
        return Err(format!("未在 proxy-groups 中找到策略组「{group_name}」"));
    };

    let mut proxies_hdr: Option<(usize, usize)> = None;
    for idx in start..end {
        let (head, _) = split_yaml_inline_comment(&lines[idx]);
        let trimmed = head.trim();
        let body = trimmed.strip_prefix("- ").unwrap_or(trimmed);
        if body == "proxies:" || body.starts_with("proxies: ") {
            proxies_hdr = Some((idx, leading_spaces(&lines[idx])));
            break;
        }
    }
    let Some((hdr_idx, hdr_indent)) = proxies_hdr else {
        return Err(format!("策略组「{group_name}」没有可排序的静态 proxies 列表"));
    };

    let (head, comment) = split_yaml_inline_comment(&lines[hdr_idx]);
    let trimmed = head.trim();
    if let Some(rest) = trimmed.strip_prefix("proxies:") {
        let r = rest.trim();
        if r.starts_with('[') && r.ends_with(']') {
            let mut items: Vec<String> = r[1..r.len() - 1]
                .split(',')
                .map(strip_yaml_quotes)
                .filter(|s| !s.is_empty())
                .collect();
            let Some(pos) = items.iter().position(|m| m.eq_ignore_ascii_case(member_name)) else {
                return Err(format!("策略组「{group_name}」中未找到成员「{member_name}」"));
            };
            if pos == 0 {
                return Err(format!("「{member_name}」已经是「{group_name}」的首选节点"));
            }
            let chosen = items.remove(pos);
            items.insert(0, chosen);
            let formatted: Vec<String> = items.iter().map(|s| quote_yaml_scalar(s)).collect();
            let pfx = " ".repeat(hdr_indent);
            let mut new_line = format!("{pfx}proxies: [{}]", formatted.join(", "));
            if !comment.is_empty() {
                new_line.push_str(" # ");
                new_line.push_str(&comment);
            }
            lines[hdr_idx] = new_line;
            let mut out = lines.join(eol);
            out.push_str(eol);
            return Ok(out);
        }
    }

    // Multi-line `proxies:` list
    let mut item_indices = Vec::new();
    for idx in (hdr_idx + 1)..end {
        let t = lines[idx].trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if leading_spaces(&lines[idx]) <= hdr_indent && !t.starts_with("- ") {
            break;
        }
        if t.starts_with("- ") {
            item_indices.push(idx);
        }
    }
    let Some(pos) = item_indices.iter().position(|&idx| {
        let body = split_yaml_inline_comment(&lines[idx]).0.trim();
        body.strip_prefix("- ")
            .map(strip_yaml_quotes)
            .is_some_and(|m| m.eq_ignore_ascii_case(member_name))
    }) else {
        return Err(format!("策略组「{group_name}」中未找到成员「{member_name}」"));
    };
    if pos == 0 {
        return Err(format!("「{member_name}」已经是「{group_name}」的首选节点"));
    }
    let target_idx = item_indices[pos];
    let first_idx = item_indices[0];
    let moved_line = lines.remove(target_idx);
    lines.insert(first_idx, moved_line);

    let mut out = lines.join(eol);
    out.push_str(eol);
    Ok(out)
}

/// Inspects a mihomo policy group's source binding: `(include_all_proxies, use_providers)`.
pub fn mihomo_group_source_binding(yaml_text: &str, group_name: &str) -> (bool, Vec<String>) {
    let lines: Vec<&str> = yaml_text.lines().collect();
    let Some((start, end, _, _)) = find_mihomo_group_item(&lines, group_name) else {
        return (false, Vec::new());
    };
    let mut include_all = false;
    let mut providers = Vec::new();
    let mut in_use = false;
    let mut use_indent = 0usize;

    for line in &lines[start..end] {
        let head = split_yaml_inline_comment(line).0;
        let trimmed = head.trim();
        if trimmed.is_empty() {
            continue;
        }
        let body = trimmed.strip_prefix("- ").unwrap_or(trimmed);
        if in_use {
            if leading_spaces(head) <= use_indent && !trimmed.starts_with("- ") {
                in_use = false;
            } else if let Some(item) = trimmed.strip_prefix("- ") {
                let v = strip_yaml_quotes(item);
                if !v.is_empty() {
                    providers.push(v);
                }
                continue;
            }
        }
        if let Some(rest) = body
            .strip_prefix("include-all-proxies:")
            .or_else(|| body.strip_prefix("include-all:"))
        {
            if rest.trim().eq_ignore_ascii_case("true") {
                include_all = true;
            }
        } else if let Some(rest) = body.strip_prefix("use:") {
            let r = rest.trim();
            if r.starts_with('[') && r.ends_with(']') {
                for item in r[1..r.len() - 1].split(',') {
                    let v = strip_yaml_quotes(item);
                    if !v.is_empty() {
                        providers.push(v);
                    }
                }
            } else {
                in_use = true;
                use_indent = leading_spaces(head);
            }
        }
    }
    (include_all, providers)
}

/// Switches a mihomo `select` policy group's source between `include-all-proxies: true` (`None`)
/// and a specific `proxy-provider` via `use: [<provider>]` (`Some(provider)`).
pub fn replace_mihomo_group_source(
    yaml_text: &str,
    group_name: &str,
    provider_name: Option<&str>,
) -> Result<String, String> {
    let eol = if yaml_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = yaml_text.lines().map(String::from).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let Some((start, end, item_indent, kind)) = find_mihomo_group_item(&refs, group_name) else {
        return Err(format!("未在 proxy-groups 中找到策略组「{group_name}」"));
    };
    if !kind.eq_ignore_ascii_case("select") && !kind.is_empty() {
        return Err("只有手动选择（select）策略组支持切换订阅源".into());
    }

    let prop_indent = item_indent + 2;
    let pfx = " ".repeat(prop_indent);

    // Keep non-source lines (name, type, filter, icon, etc.), stripping old `use:`, `proxies:`, `include-all*`.
    let mut kept = Vec::new();
    let mut idx = start;
    while idx < end {
        let raw = &lines[idx];
        let head = split_yaml_inline_comment(raw).0;
        let trimmed = head.trim();
        let is_prop_key = idx > start && leading_spaces(head) == prop_indent;
        if is_prop_key
            && (trimmed.starts_with("include-all-proxies:")
                || trimmed.starts_with("include-all:")
                || trimmed == "use:"
                || trimmed.starts_with("use: ")
                || trimmed == "proxies:"
                || trimmed.starts_with("proxies: "))
        {
            let has_inline_val = trimmed
                .split_once(':')
                .is_some_and(|(_, v)| !v.trim().is_empty());
            idx += 1;
            if !has_inline_val {
                while idx < end {
                    let jt = lines[idx].trim();
                    if !jt.is_empty()
                        && !jt.starts_with('#')
                        && leading_spaces(&lines[idx]) <= prop_indent
                        && !jt.starts_with("- ")
                    {
                        break;
                    }
                    idx += 1;
                }
            }
            continue;
        }
        kept.push(raw.clone());
        idx += 1;
    }

    if let Some(prov) = provider_name.map(str::trim).filter(|s| !s.is_empty()) {
        kept.push(format!("{pfx}use:"));
        kept.push(format!("{pfx}  - {}", quote_yaml_scalar(prov)));
    } else {
        kept.push(format!("{pfx}include-all-proxies: true"));
    }

    lines.splice(start..end, kept);
    let mut out = lines.join(eol);
    out.push_str(eol);
    Ok(out)
}

/// Evaluates a domain against mihomo rules (from `/rules` API or local YAML)
/// and resolves the policy group chain using `groups`.
pub fn explain_domain_against_rules(
    domain: &str,
    rules: &[(String, String, String)], // (type, payload, proxy)
    groups: &[PolicyGroup],
    rule_provider_files: &HashMap<String, Vec<String>>,
) -> RouteExplain {
    let started = std::time::Instant::now();
    let host = domain.trim().trim_end_matches('.').to_ascii_lowercase();

    let mut matched_rule = String::new();
    let mut ruleset_name = String::new();
    let mut matched_subrule = String::new();
    let mut policy_group = String::new();

    for (rtype, payload, proxy) in rules {
        let rt = rtype.trim().to_ascii_uppercase();
        let pl = payload.trim().to_ascii_lowercase();
        let display_rt = match rt.as_str() {
            "DOMAIN" => "DOMAIN",
            "DOMAIN-SUFFIX" | "DOMAINSUFFIX" => "DOMAIN-SUFFIX",
            "DOMAIN-KEYWORD" | "DOMAINKEYWORD" => "DOMAIN-KEYWORD",
            "RULE-SET" | "RULESET" => "RULE-SET",
            "MATCH" | "FINAL" => "MATCH",
            _ => rt.as_str(),
        };
        let hit = match display_rt {
            "DOMAIN" => host == pl,
            "DOMAIN-SUFFIX" => {
                host == pl || host.ends_with(&format!(".{pl}"))
            }
            "DOMAIN-KEYWORD" => !pl.is_empty() && host.contains(&pl),
            "RULE-SET" => {
                if let Some(entries) = rule_provider_files.get(payload.trim()) {
                    if let Some(sub) = match_domain_in_ruleset(&host, entries) {
                        ruleset_name = payload.trim().to_string();
                        matched_subrule = sub;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            "MATCH" => true,
            _ => false,
        };
        if hit {
            matched_rule = if payload.is_empty() || display_rt == "MATCH" {
                format!("{display_rt},{proxy}")
            } else {
                format!("{display_rt},{payload},{proxy}")
            };
            policy_group = proxy.trim().to_string();
            break;
        }
    }

    if policy_group.is_empty() {
        matched_rule = "MATCH,DIRECT".to_string();
        policy_group = "DIRECT".to_string();
    }

    let final_node = resolve_group_chain(&policy_group, groups);
    let duration = format!("{}ms", started.elapsed().as_millis().max(1));

    RouteExplain {
        query: host,
        matched_rule,
        ruleset_name,
        matched_subrule,
        rule_source: "mihomo 规则引擎".to_string(),
        policy_group,
        final_node,
        duration,
    }
}

fn match_domain_in_ruleset(host: &str, entries: &[String]) -> Option<String> {
    for raw in entries {
        let line = raw.trim().trim_start_matches("- ").trim_matches('\'').trim_matches('"');
        if line.is_empty() || line.starts_with('#') || line.eq_ignore_ascii_case("payload:") {
            continue;
        }
        // Classical format: DOMAIN-SUFFIX,google.com
        if let Some((kw, rest)) = line.split_once(',') {
            let val = rest.split(',').next().unwrap_or("").trim().to_ascii_lowercase();
            match kw.trim().to_ascii_uppercase().as_str() {
                "DOMAIN" if host == val => return Some(line.to_string()),
                "DOMAIN-SUFFIX" if host == val || host.ends_with(&format!(".{val}")) => {
                    return Some(line.to_string());
                }
                "DOMAIN-KEYWORD" if !val.is_empty() && host.contains(&val) => {
                    return Some(line.to_string());
                }
                _ => {}
            }
        } else {
            // Domain behavior format: `+.google.com` or `.google.com` or `google.com`
            let clean = line.to_ascii_lowercase();
            if let Some(suf) = clean.strip_prefix("+.").or_else(|| clean.strip_prefix('.')) {
                if host == suf || host.ends_with(&format!(".{suf}")) {
                    return Some(line.to_string());
                }
            } else if host == clean {
                return Some(line.to_string());
            }
        }
    }
    None
}

pub fn resolve_group_chain(start: &str, groups: &[PolicyGroup]) -> String {
    let mut current = start.to_string();
    for _ in 0..8 {
        if matches!(current.as_str(), "DIRECT" | "REJECT" | "REJECT-DROP") {
            return current;
        }
        let Some(group) = groups.iter().find(|g| g.id == current) else {
            return current;
        };
        if group.selected_node.is_empty() || group.selected_node == current {
            return current;
        }
        current = group.selected_node.clone();
    }
    current
}

/// Loads local cached rule-provider text files for rule explanation.
pub fn load_local_rule_provider_lines(
    config_dir: &Path,
    providers: &[YamlProvider],
) -> HashMap<String, Vec<String>> {
    let mut map = HashMap::new();
    for p in providers.iter().filter(|p| !p.is_proxy) {
        let Some(rel) = p.path.as_deref() else {
            continue;
        };
        let path = if Path::new(rel).is_absolute() {
            Path::new(rel).to_path_buf()
        } else {
            config_dir.join(rel.trim_start_matches("./"))
        };
        if let Ok(text) = fs::read_to_string(&path) {
            map.insert(p.name.clone(), text.lines().map(String::from).collect());
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_YAML: &str = r#"mixed-port: 7890
external-controller: 0.0.0.0:9090
secret: my-secret-token

dns:
  enable: true
  nameserver:
    - https://1.1.1.1/dns-query#DNS Relay
  nameserver-policy:
    # 字节系
    '*.jianying.com': 223.5.5.5
    '*.tail2e48d0.ts.net': 100.100.100.100

hosts:
  nas.local: 192.168.1.10

proxy-providers:
  main:
    type: http
    url: https://sub.example.com/api/v1/subscribe?token=abc123&target=clash
    path: ./providers/main.yaml
    interval: 3600

proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - HK-01
  - name: AI
    type: select
    proxies:
      - Proxy
      - US-01

rules:
  # 局域网直连
  - GEOSITE,private,DIRECT
  - DST-PORT,22,DIRECT
  - DOMAIN-SUFFIX,openai.com,AI # AI 核心
  # surge-pilot-disabled: - DOMAIN,disabled.example.com,Proxy
  - 'PROCESS-PATH,C:\Program Files\Cursor\Cursor.exe,AI'
  - RULE-SET,google,AI
  - GEOIP,CN,DIRECT
  - MATCH,Proxy
"#;

    #[test]
    fn lossless_rules_roundtrip_and_insert() {
        let tpl = parse_mihomo_rules_template(SAMPLE_YAML);
        assert_eq!(tpl.baseline.len(), 3);
        assert_eq!(tpl.baseline[0].value, "openai.com");
        assert_eq!(tpl.baseline[0].note, "AI 核心");
        assert!(tpl.baseline[0].enabled);
        assert_eq!(tpl.baseline[1].value, "disabled.example.com");
        assert!(!tpl.baseline[1].enabled);
        assert_eq!(tpl.baseline[2].rule_type, RuleType::ProcessName);
        assert!(tpl.baseline[2].value.contains("Cursor.exe"));

        // Add a new rule at the top (id > baseline)
        let mut rules = tpl.baseline.clone();
        rules.insert(
            0,
            OverrideRule {
                id: 99,
                rule_type: RuleType::DomainSuffix,
                value: "anthropic.com".into(),
                group: "AI".into(),
                extra_flags: "extended-matching".into(),
                enabled: true,
                note: "Claude".into(),
            },
        );

        let updated = splice_mihomo_rules(SAMPLE_YAML, &tpl, tpl.baseline.len(), &rules, true);
        assert!(updated.contains("  - DOMAIN-SUFFIX,anthropic.com,AI # Claude"));
        assert!(!updated.contains("extended-matching"));
        assert!(updated.contains("# 局域网直连"));
        assert!(updated.contains("# surge-pilot-disabled: - DOMAIN,disabled.example.com,Proxy"));
        assert!(updated.contains("mixed-port: 7890"));
    }

    #[test]
    fn parses_and_edits_mihomo_hosts_and_nameserver_policy() {
        let entries = parse_mihomo_hosts(SAMPLE_YAML);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].name, "*.jianying.com");
        assert_eq!(entries[0].target, "server:223.5.5.5");
        assert_eq!(entries[0].section.as_deref(), Some("字节系"));
        assert!(entries[1].protected());
        assert_eq!(entries[2].name, "nas.local");
        assert_eq!(entries[2].target, "192.168.1.10");

        // Add a new DNS server policy
        let next = edit_mihomo_hosts(
            SAMPLE_YAML,
            &entries,
            &BTreeSet::new(),
            HostEdit::Set("*.bilibili.com".into(), "server:223.5.5.5".into()),
        )
        .unwrap();
        assert!(next.contains("'*.bilibili.com': 223.5.5.5"));

        // Disable an existing entry
        let mut ids = BTreeSet::new();
        ids.insert(entries[0].index);
        let disabled = edit_mihomo_hosts(SAMPLE_YAML, &entries, &ids, HostEdit::Enable(false)).unwrap();
        assert!(disabled.contains("# pilot-off: '*.jianying.com': 223.5.5.5"));
    }

    #[test]
    fn extracts_controller_providers_and_replaces_url() {
        let (ctrl, sec) = extract_controller_info(SAMPLE_YAML);
        assert_eq!(ctrl.as_deref(), Some("http://127.0.0.1:9090"));
        assert_eq!(sec.as_deref(), Some("my-secret-token"));

        let providers = extract_providers(SAMPLE_YAML);
        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0].name, "main");
        assert!(providers[0].is_proxy);

        let replaced = replace_proxy_provider_url(
            SAMPLE_YAML,
            "https://sub.example.com/api/v1/subscribe?token=abc123&target=clash",
            "https://newsub.example.com/clash?k=999",
        )
        .unwrap();
        assert!(replaced.contains("https://newsub.example.com/clash?k=999"));
        assert!(!replaced.contains("abc123"));

        let masked = mask_mihomo_yaml(SAMPLE_YAML);
        assert!(!masked.contains("my-secret-token"));
        assert!(!masked.contains("abc123"));
        assert!(masked.contains("https://sub.example.com/…"));
    }

    #[test]
    fn explains_domain_and_resolves_proxy_chain() {
        let groups = vec![
            PolicyGroup {
                id: "Proxy".into(),
                label: "Proxy".into(),
                kind: "Selector".into(),
                selected_node: "HK-01".into(),
                options: vec!["HK-01".into()],
            },
            PolicyGroup {
                id: "AI".into(),
                label: "AI".into(),
                kind: "Selector".into(),
                selected_node: "Proxy".into(),
                options: vec!["Proxy".into(), "US-01".into()],
            },
        ];
        let rules = vec![
            ("DOMAIN-SUFFIX".into(), "openai.com".into(), "AI".into()),
            ("MATCH".into(), String::new(), "Proxy".into()),
        ];
        let explain = explain_domain_against_rules("api.openai.com", &rules, &groups, &HashMap::new());
        assert_eq!(explain.policy_group, "AI");
        assert_eq!(explain.final_node, "HK-01");
        assert_eq!(explain.matched_rule, "DOMAIN-SUFFIX,openai.com,AI");
    }

    #[test]
    fn parses_and_edits_mihomo_local_proxies_losslessly() {
        let yaml = r#"mixed-port: 7890
proxies:
  - name: "DNS Relay HK"
    type: ss
    server: 198.51.100.10
    port: 13005
    cipher: aes-128-gcm
    password: secret-hk-password
    udp: true
    ws-opts:
      path: /ws
      headers:
        Host: example.com
  - { name: "DNS Relay US", type: vless, server: us.example.com, port: 443, uuid: "11111111-2222-3333-4444-555555555555", tls: true }

proxy-groups:
  - name: DNS Relay
    type: fallback
    proxies:
      - DNS Relay HK
      - DNS Relay US
"#;

        let parsed = parse_mihomo_local_proxies(yaml);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "DNS Relay HK");
        assert_eq!(parsed[0].protocol, "ss");
        assert_eq!(parsed[0].server, "198.51.100.10");
        assert_eq!(parsed[0].port, 13005);
        assert!(parsed[0].params.contains("cipher=aes-128-gcm"));
        assert!(parsed[0].params.contains("ws-opts={"));
        assert_eq!(parsed[1].name, "DNS Relay US");
        assert_eq!(parsed[1].protocol, "vless");
        assert_eq!(parsed[1].server, "us.example.com");
        assert_eq!(parsed[1].port, 443);

        // Lossless IP/port change on multi-line item preserves password & nested ws-opts verbatim
        let edited_hk = upsert_mihomo_local_proxy(
            yaml,
            Some("DNS Relay HK"),
            &crate::surge::proxies::LocalProxyEdit {
                name: "DNS Relay HK".into(),
                protocol: "ss".into(),
                server: "203.0.113.88".into(),
                port: 13099,
                params: None,
            },
        )
        .unwrap();
        assert!(edited_hk.contains("server: 203.0.113.88"));
        assert!(edited_hk.contains("port: 13099"));
        assert!(edited_hk.contains("password: secret-hk-password"));
        assert!(edited_hk.contains("ws-opts:\n      path: /ws\n      headers:\n        Host: example.com"));

        // Lossless IP change on inline `{...}` item preserves uuid & tls
        let edited_us = upsert_mihomo_local_proxy(
            &edited_hk,
            Some("DNS Relay US"),
            &crate::surge::proxies::LocalProxyEdit {
                name: "DNS Relay US".into(),
                protocol: "vless".into(),
                server: "198.51.100.77".into(),
                port: 8443,
                params: None,
            },
        )
        .unwrap();
        assert!(edited_us.contains("server: 198.51.100.77"));
        assert!(edited_us.contains("port: 8443"));
        assert!(edited_us.contains("11111111-2222-3333-4444-555555555555"));
        assert!(edited_us.contains("tls: true"));

        // Creating new proxy with Surge-style param aliases normalizes to mihomo keys
        let created = upsert_mihomo_local_proxy(
            &edited_us,
            None,
            &crate::surge::proxies::LocalProxyEdit {
                name: "HomeStatic".into(),
                protocol: "ss".into(),
                server: "192.0.2.5".into(),
                port: 8388,
                params: Some("encrypt-method=aes-256-gcm, password=pw123, udp-relay=true".into()),
            },
        )
        .unwrap();
        assert!(created.contains("name: HomeStatic"));
        assert!(created.contains("cipher: aes-256-gcm"));
        assert!(created.contains("udp: true"));

        // Reject duplicate name
        assert!(
            upsert_mihomo_local_proxy(
                &created,
                None,
                &crate::surge::proxies::LocalProxyEdit {
                    name: "HomeStatic".into(),
                    protocol: "ss".into(),
                    server: "192.0.2.6".into(),
                    port: 8388,
                    params: None,
                },
            )
            .is_err()
        );

        // Delete newly added proxy
        let deleted = delete_mihomo_local_proxy(&created, "HomeStatic").unwrap();
        assert!(!deleted.contains("HomeStatic"));
        assert!(deleted.contains("DNS Relay HK"));
        assert!(deleted.contains("DNS Relay US"));

        // Create into YAML without an existing `proxies:` section inserts it before `proxy-groups:`
        let minimal = "proxy-groups:\n  - name: Proxy\n    type: select\n    proxies: [DIRECT]\n";
        let inserted = upsert_mihomo_local_proxy(
            minimal,
            None,
            &crate::surge::proxies::LocalProxyEdit {
                name: "Node1".into(),
                protocol: "trojan".into(),
                server: "198.51.100.1".into(),
                port: 443,
                params: Some("password=abc".into()),
            },
        )
        .unwrap();
        assert!(inserted.find("proxies:\n").unwrap() < inserted.find("proxy-groups:\n").unwrap());
        assert_eq!(parse_mihomo_local_proxies(&inserted).len(), 1);
    }

    #[test]
    fn promotes_mihomo_fallback_group_member_block_and_inline() {
        let block_yaml = r#"proxy-groups:
  - name: DNS Relay
    type: fallback
    url: http://www.gstatic.com/generate_204
    interval: 300
    proxies:
      - DNS Relay HK
      - DNS Relay US
      - DIRECT
"#;
        let promoted = promote_mihomo_group_member(block_yaml, "DNS Relay", "DNS Relay US").unwrap();
        let hk_pos = promoted.find("- DNS Relay HK").unwrap();
        let us_pos = promoted.find("- DNS Relay US").unwrap();
        assert!(us_pos < hk_pos, "US should now precede HK:\n{promoted}");
        assert!(promoted.contains("interval: 300"));
        assert!(promote_mihomo_group_member(&promoted, "DNS Relay", "DNS Relay US").is_err());

        let inline_yaml = r#"proxy-groups:
  - name: DNS Relay
    type: fallback
    proxies: ["DNS Relay HK", "DNS Relay US"]
"#;
        let promoted_inline =
            promote_mihomo_group_member(inline_yaml, "DNS Relay", "DNS Relay US").unwrap();
        let us_i = promoted_inline.find("DNS Relay US").unwrap();
        let hk_i = promoted_inline.find("DNS Relay HK").unwrap();
        assert!(us_i < hk_i, "inline promote failed:\n{promoted_inline}");
    }

    #[test]
    fn reads_and_replaces_mihomo_group_source() {
        let yaml = r#"proxy-providers:
  SubA:
    type: http
    url: https://a.example.com/sub
  SubB:
    type: http
    url: https://b.example.com/sub

proxy-groups:
  - name: AI
    type: select
    use:
      - SubA
    filter: "US|JP"
  - name: DNS Relay
    type: fallback
    proxies:
      - DNS Relay HK
"#;
        assert_eq!(
            mihomo_group_source_binding(yaml, "AI"),
            (false, vec!["SubA".to_string()])
        );

        let to_b = replace_mihomo_group_source(yaml, "AI", Some("SubB")).unwrap();
        assert_eq!(
            mihomo_group_source_binding(&to_b, "AI"),
            (false, vec!["SubB".to_string()])
        );
        assert!(to_b.contains("filter: \"US|JP\""), "filter must be preserved:\n{to_b}");
        assert!(to_b.contains("DNS Relay"), "other groups must remain intact");

        let to_all = replace_mihomo_group_source(&to_b, "AI", None).unwrap();
        assert_eq!(
            mihomo_group_source_binding(&to_all, "AI"),
            (true, Vec::new())
        );
        assert!(to_all.contains("include-all-proxies: true"));
        assert!(!to_all.contains("- SubB"));

        // Non-select group must be rejected
        assert!(replace_mihomo_group_source(yaml, "DNS Relay", Some("SubA")).is_err());
    }
}
