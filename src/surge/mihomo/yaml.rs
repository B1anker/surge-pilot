use super::super::{OverrideRule, PolicyGroup, RouteExplain, RuleType, split_surge_csv};
use crate::surge::hosts::{Edit as HostEdit, Entry as HostEntry};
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
}
