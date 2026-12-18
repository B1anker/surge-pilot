pub mod hosts;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const SURGE_CLI_PATH: &str = "/Applications/Surge.app/Contents/Applications/surge-cli";
fn support() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("HOME is required"))
        .join("Library/Application Support/Surge Pilot")
}
mod draft;

pub fn has_surge_cli() -> bool {
    Path::new(SURGE_CLI_PATH).is_file()
}

pub fn get_live_active_profile_name() -> Option<String> {
    if !has_surge_cli() {
        return None;
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["profile", "current"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .find_map(|line| line.trim().strip_prefix("Current Profile:"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyGroup {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub selected_node: String,
    pub options: Vec<String>,
}

impl PolicyGroup {
    pub fn subtitle(&self) -> String {
        if !self.selected_node.is_empty() {
            format!("当前节点: {}", self.selected_node)
        } else {
            self.kind.clone()
        }
    }
}

pub fn get_live_policy_groups() -> Vec<PolicyGroup> {
    if !has_surge_cli() {
        return Vec::new();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["policy-group", "list"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut groups = Vec::new();
    let mut current: Option<PolicyGroup> = None;
    let mut in_options = false;

    for raw in stdout.lines() {
        if raw.trim().is_empty() {
            if let Some(g) = current.take() {
                groups.push(g);
            }
            in_options = false;
            continue;
        }
        if !raw.starts_with(' ') && !raw.starts_with('\t') {
            if let Some(g) = current.take() {
                groups.push(g);
            }
            in_options = false;
            let line = raw.trim();
            let (name, kind) = match line.rfind(" (") {
                Some(idx) if line.ends_with(')') => (&line[..idx], &line[idx + 2..line.len() - 1]),
                _ => (line, "策略组"),
            };
            current = Some(PolicyGroup {
                id: name.to_string(),
                label: name.to_string(),
                kind: kind.to_string(),
                selected_node: String::new(),
                options: Vec::new(),
            });
        } else if let Some(ref mut g) = current {
            let trimmed = raw.trim();
            if let Some(selected) = trimmed.strip_prefix("Selected:") {
                g.selected_node = selected.trim().to_string();
                in_options = false;
            } else if trimmed == "Options:" {
                in_options = true;
            } else if in_options {
                let opt = trimmed.split(" [POLICY::").next().unwrap_or(trimmed).trim();
                let opt = match opt.rfind(" (") {
                    Some(i) if opt.ends_with(')') => opt[..i].trim(),
                    _ => opt,
                };
                if !opt.is_empty() {
                    g.options.push(opt.to_string());
                }
            }
        }
    }
    if let Some(g) = current.take() {
        groups.push(g);
    }

    if !groups.is_empty() {
        if !groups.iter().any(|g| g.id == "DIRECT") {
            groups.push(PolicyGroup {
                id: "DIRECT".to_string(),
                label: "DIRECT".to_string(),
                kind: "内置直连".to_string(),
                selected_node: "直连本机网络".to_string(),
                options: Vec::new(),
            });
        }
        if !groups.iter().any(|g| g.id == "REJECT") {
            groups.push(PolicyGroup {
                id: "REJECT".to_string(),
                label: "REJECT".to_string(),
                kind: "内置拦截".to_string(),
                selected_node: "拒绝连接".to_string(),
                options: Vec::new(),
            });
        }
    }

    groups
}

/// Runs `surge-cli test-group <group>` and returns a concise latency/result summary.
pub fn test_policy_group_latency(group_name: &str) -> Result<String, String> {
    if !has_surge_cli() {
        return Err("未找到 surge-cli".to_string());
    }
    let start = Instant::now();
    let output = Command::new(SURGE_CLI_PATH)
        .args(["test-group", group_name])
        .output()
        .map_err(|e| format!("测速失败: {e}"))?;
    let elapsed_ms = start.elapsed().as_millis();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if output.status.success() {
        let info = if !stdout.is_empty() {
            stdout.replace("New selected policy:", "推荐节点:")
        } else {
            "测速完成".to_string()
        };
        Ok(format!("{info} · 耗时 {elapsed_ms} ms"))
    } else {
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}

#[derive(Clone, Debug)]
pub struct ExternalResource {
    pub kind: String,
    pub location: String,
    pub status: String,
    pub title: String,
    pub url_masked: String,
    pub updated_at: String,
}

fn mask_sensitive_url(raw: &str) -> String {
    if let Ok(url) = url::Url::parse(raw) {
        return format!("{}/…", url.origin().ascii_serialization());
    }
    "本地资源".into()
}

fn safe_ruleset_display_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.contains("://") {
        let name = Path::new(trimmed)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(trimmed);
        return (!name.is_empty()).then(|| name.to_string());
    }
    let url = url::Url::parse(trimmed).ok()?;
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() {
        return None;
    }
    let seg = url.path_segments()?.next_back()?.trim();
    let lower = seg.to_ascii_lowercase();
    if !(lower.ends_with(".list") || lower.ends_with(".txt") || lower.ends_with(".conf")) {
        return None;
    }
    if seg.len() > 64
        || !seg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return None;
    }
    Some(seg.to_string())
}

pub fn fetch_external_resources(active_profile_name: &str) -> Vec<ExternalResource> {
    let mut items = Vec::new();

    // 1. Parse #!include airport subscriptions directly from active .conf (masked!)
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    let conf_path = PathBuf::from(&home)
        .join("Library/Application Support/Surge/Profiles")
        .join(format!("{active_profile_name}.conf"));

    if let Ok(content) = fs::read_to_string(&conf_path) {
        let mut current_section = String::new();
        for raw in content.lines() {
            let line = raw.trim();
            if line.starts_with('[') && line.ends_with(']') {
                current_section = line.to_string();
                continue;
            }
            if let Some(rest) = line.strip_prefix("#!include") {
                if current_section.eq_ignore_ascii_case("[Proxy]") {
                    let url = rest.trim().split_whitespace().next().unwrap_or("");
                    if !url.is_empty() {
                        let masked = mask_sensitive_url(url);
                        let host = extract_host(url);
                        items.push(ExternalResource {
                            kind: "机场订阅 (#!include)".to_string(),
                            location: if url.starts_with("http") {
                                "remote".to_string()
                            } else {
                                "local".to_string()
                            },
                            status: "active".to_string(),
                            title: if host.is_empty() {
                                "机场节点订阅".to_string()
                            } else {
                                format!("机场订阅 · {host}")
                            },
                            url_masked: masked,
                            updated_at: "托管自动同步".to_string(),
                        });
                    }
                }
            }
        }
    }

    // 2. Fetch live external resources from surge-cli
    if has_surge_cli() {
        if let Ok(output) = Command::new(SURGE_CLI_PATH)
            .args(["external-resource", "list"])
            .output()
        {
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let mut cur: Option<ExternalResource> = None;

                for raw in stdout.lines() {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if !raw.starts_with(' ') && !raw.starts_with('\t') {
                        if let Some(r) = cur.take() {
                            items.push(r);
                        }
                        // Format: "<key> [ruleset, remote, ready]"
                        let (_key, meta) = match trimmed.split_once('[') {
                            Some((k, m)) => (k.trim(), m.trim_end_matches(']')),
                            None => (trimmed, ""),
                        };
                        let meta_parts: Vec<&str> = meta.split(',').map(|s| s.trim()).collect();
                        let raw_kind = meta_parts.first().copied().unwrap_or("resource");
                        let kind = match raw_kind {
                            "policy-group" => "机场节点列表".to_string(),
                            "ruleset" => "外部规则集".to_string(),
                            other => other.to_string(),
                        };
                        let location = meta_parts.get(1).copied().unwrap_or("").to_string();
                        let status = meta_parts.get(2).copied().unwrap_or("ready").to_string();

                        cur = Some(ExternalResource {
                            kind,
                            location,
                            status,
                            title: String::new(),
                            url_masked: String::new(),
                            updated_at: String::new(),
                        });
                    } else if let Some(ref mut r) = cur {
                        if let Some(upd) = trimmed.strip_prefix("Updated:") {
                            r.updated_at = upd.trim().to_string();
                        } else if r.url_masked.is_empty() {
                            let masked = mask_sensitive_url(trimmed);
                            r.title = safe_ruleset_display_name(trimmed)
                                .unwrap_or_else(|| masked.clone());
                            r.url_masked = masked;
                        }
                    }
                }
                if let Some(r) = cur.take() {
                    items.push(r);
                }
            }
        }
    }

    items
}

pub fn update_all_external_resources() -> Result<String, String> {
    if !has_surge_cli() {
        return Err("未找到 surge-cli".to_string());
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["external-resource", "update", "all"])
        .output()
        .map_err(|e| format!("更新失败: {e}"))?;
    if output.status.success() {
        Ok("已触发 Surge 更新全部外部订阅与规则集".to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if !stderr.is_empty() {
            stderr
        } else {
            "更新外部资源失败".to_string()
        })
    }
}

#[derive(Clone, Debug)]
pub struct RouteExplain {
    pub query: String,
    pub matched_rule: String,
    pub ruleset_name: String,
    pub matched_subrule: String,
    pub rule_source: String,
    pub policy_group: String,
    pub final_node: String,
    pub duration: String,
}

impl RouteExplain {
    pub fn display_rule(&self) -> String {
        if !self.ruleset_name.is_empty() {
            format!("RULE-SET · {}", self.ruleset_name)
        } else {
            self.matched_rule.clone()
        }
    }

    pub fn is_ruleset_match(&self) -> bool {
        !self.ruleset_name.is_empty() || self.matched_rule.starts_with("RULE-SET,")
    }

    pub fn is_final_fallback(&self) -> bool {
        self.matched_rule.starts_with("FINAL,")
    }
}

pub fn explain_domain_via_cli(domain: &str) -> Result<RouteExplain, String> {
    if !has_surge_cli() {
        return Err("未找到 surge-cli".to_string());
    }
    let clean = normalize_input(domain, RuleType::DomainSuffix);
    if clean.is_empty() {
        return Err("请输入有效域名".to_string());
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["rule", "explain", &clean])
        .output()
        .map_err(|e| format!("执行失败: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !output.status.success() || stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if !stderr.is_empty() {
            stderr
        } else {
            "无法解析该目标".to_string()
        });
    }

    Ok(parse_explanation(&stdout, &clean))
}
fn parse_explanation(stdout: &str, clean: &str) -> RouteExplain {
    let mut path = false;
    let mut matched_rule = String::new();
    let mut ruleset_name = String::new();
    let mut matched_subrule = String::new();
    let mut rule_source = String::new();
    let mut policy_group = String::new();
    let mut final_node = String::new();
    let mut duration = String::new();

    for line in stdout.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("Matched rule:") {
            let raw_rule = rest.split("#!").next().unwrap_or(rest).trim();
            let raw_parts = split_surge_csv(raw_rule);
            if raw_parts
                .first()
                .is_some_and(|k| k.eq_ignore_ascii_case("RULE-SET"))
            {
                if let Some(src) = raw_parts.get(1) {
                    if let Some(name) = safe_ruleset_display_name(src) {
                        ruleset_name = name;
                    }
                }
            }
            matched_rule = raw_rule
                .split(',')
                .map(|v| {
                    if v.contains("://") {
                        mask_sensitive_url(v)
                    } else {
                        v.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(",");
        } else if let Some(rest) = l.strip_prefix("Matched in rule set:") {
            let rest = rest.trim();
            let (sub, in_part) = match rest.split_once(" (in ") {
                Some((s, tail)) => (s.trim(), Some(tail.trim_end_matches(')').trim())),
                None => (rest, None),
            };
            if !sub.is_empty() {
                matched_subrule = sub.to_string();
            }
            if ruleset_name.is_empty() {
                if let Some(src) = in_part.and_then(safe_ruleset_display_name) {
                    ruleset_name = src;
                }
            }
        } else if let Some(rest) = l.strip_prefix("Rule matched:") {
            let rest = rest.trim();
            if let Some(rs) = rest.strip_prefix("RULE-SET ") {
                let name = rs.trim();
                if !name.is_empty() && !name.contains("://") {
                    ruleset_name = name.to_string();
                }
            }
        } else if let Some(rest) = l.strip_prefix("Sub-rule matched:") {
            if matched_subrule.is_empty() {
                let sub = rest.split("(in ").next().unwrap_or(rest).trim();
                if !sub.is_empty() {
                    matched_subrule = sub.to_string();
                }
            }
        } else if let Some(rest) = l.strip_prefix("Rule source:") {
            rule_source = rest.trim().to_string();
        } else if let Some(rest) = l.strip_prefix("Final policy:") {
            final_node = rest.trim().to_string();
        } else if let Some(rest) = l.strip_prefix("Duration:") {
            duration = rest.trim().to_string();
        } else if let Some(rest) = l
            .strip_prefix("Policy decision path:")
            .or_else(|| l.strip_prefix("Decision path:"))
        {
            path = true;
            if let Some((name, _)) = rest.split_once("->") {
                policy_group = name.trim().to_string();
            }
        } else if path && policy_group.is_empty() {
            if let Some((name, _)) = l.split_once("->") {
                policy_group = name.split(" (").next().unwrap().trim().to_string();
            }
        }
    }
    if policy_group.is_empty() {
        let parts = split_surge_csv(&matched_rule);
        let index = if parts.first().is_some_and(|x| x == "FINAL") {
            1
        } else {
            2
        };
        if !matches!(
            parts.first().map(String::as_str),
            Some("AND" | "OR" | "NOT")
        ) {
            policy_group = parts.get(index).cloned().unwrap_or_default();
        }
    }
    RouteExplain {
        query: clean.to_string(),
        matched_rule,
        ruleset_name,
        matched_subrule,
        rule_source,
        policy_group,
        final_node,
        duration,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostTrafficStat {
    pub host: String,
    pub hits: usize,
    pub up_bytes: u64,
    pub down_bytes: u64,
}

impl HostTrafficStat {
    pub fn total_bytes(&self) -> u64 {
        self.up_bytes.saturating_add(self.down_bytes)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppTrafficGroup {
    pub process: String,
    pub total_hits: usize,
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub hosts: Vec<HostTrafficStat>,
}

impl AppTrafficGroup {
    pub fn total_bytes(&self) -> u64 {
        self.up_bytes.saturating_add(self.down_bytes)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrafficSummary {
    pub started_at: String,
    pub down_rate_bps: u64,
    pub up_rate_bps: u64,
    pub total_down_bytes: u64,
    pub total_up_bytes: u64,
    pub direct_bytes: u64,
    pub proxy_bytes: u64,
}

#[allow(dead_code)]
impl TrafficSummary {
    pub fn total_bytes(&self) -> u64 {
        self.total_down_bytes.saturating_add(self.total_up_bytes)
    }
}

/// Parses human-readable byte sizes such as `306 B`, `15 KB`, `513.6 MB`, `6.61 GB`, `50 KB/s`.
pub fn parse_byte_size(raw: &str) -> u64 {
    let cleaned = raw.trim().trim_end_matches("/s").trim();
    let mut parts = cleaned.split_whitespace();
    let Some(num_str) = parts.next() else {
        return 0;
    };
    let Ok(val) = num_str.parse::<f64>() else {
        return 0;
    };
    let unit = parts.next().unwrap_or("B").to_ascii_uppercase();
    let mult = match unit.as_str() {
        "B" => 1.0,
        "KB" | "KIB" => 1024.0,
        "MB" | "MIB" => 1024.0 * 1024.0,
        "GB" | "GIB" => 1024.0 * 1024.0 * 1024.0,
        "TB" | "TIB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (val * mult).max(0.0).round() as u64
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        if b >= 100.0 * MB {
            format!("{:.0} MB", b / MB)
        } else {
            format!("{:.1} MB", b / MB)
        }
    } else if b >= KB {
        if b >= 100.0 * KB {
            format!("{:.0} KB", b / KB)
        } else {
            format!("{:.1} KB", b / KB)
        }
    } else {
        format!("{bytes} B")
    }
}

pub fn format_rate(bps: u64) -> String {
    format!("{}/s", format_bytes(bps))
}

fn parse_up_down_bytes(line: &str) -> (u64, u64) {
    let Some(start) = line.rfind("(Up:") else {
        return (0, 0);
    };
    let tail = &line[start + 1..];
    let inner = tail.split(')').next().unwrap_or(tail);
    let mut up = 0u64;
    let mut down = 0u64;
    for part in inner.split(',') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("Up:") {
            up = parse_byte_size(rest);
        } else if let Some(rest) = p.strip_prefix("Down:") {
            down = parse_byte_size(rest);
        }
    }
    (up, down)
}

fn parse_recent_traffic(stdout: &str) -> Vec<AppTrafficGroup> {
    let mut by_app: HashMap<String, HashMap<String, (usize, u64, u64)>> = HashMap::new();

    for line in stdout.lines() {
        let Some(lt) = line.find('<') else { continue };
        let Some(gt_rel) = line[lt + 1..].find('>') else {
            continue;
        };
        let process = line[lt + 1..lt + 1 + gt_rel].trim().to_string();
        if process.is_empty() {
            continue;
        }
        let (up, down) = parse_up_down_bytes(line);
        let after = line[lt + 1 + gt_rel + 1..].trim();
        let before_stats = after
            .rsplit_once("(Up:")
            .map(|(l, _)| l.trim())
            .unwrap_or(after);
        let mut tokens = before_stats.split_whitespace();
        let _method = tokens.next();
        let Some(raw_target) = tokens.next() else {
            continue;
        };
        let mut host = extract_host(raw_target);
        // Handle IP + (hostname) format like `14.17.79.82:443 (msg-frontier.feishu.cn)`
        if host.is_empty() {
            if let Some(next_tok) = tokens.next() {
                let inner = next_tok.trim_matches(|c| c == '(' || c == ')');
                host = extract_host(inner);
            }
        }
        if host.is_empty() || host.starts_with('[') {
            continue;
        }
        let entry = by_app
            .entry(process)
            .or_default()
            .entry(host)
            .or_insert((0, 0, 0));
        entry.0 += 1;
        entry.1 = entry.1.saturating_add(up);
        entry.2 = entry.2.saturating_add(down);
    }

    let mut groups: Vec<AppTrafficGroup> = by_app
        .into_iter()
        .map(|(process, host_map)| {
            let mut total_hits = 0usize;
            let mut total_up = 0u64;
            let mut total_down = 0u64;
            let mut hosts: Vec<HostTrafficStat> = host_map
                .into_iter()
                .map(|(host, (hits, up_bytes, down_bytes))| {
                    total_hits += hits;
                    total_up = total_up.saturating_add(up_bytes);
                    total_down = total_down.saturating_add(down_bytes);
                    HostTrafficStat {
                        host,
                        hits,
                        up_bytes,
                        down_bytes,
                    }
                })
                .collect();
            hosts.sort_by(|a, b| {
                b.total_bytes()
                    .cmp(&a.total_bytes())
                    .then_with(|| b.hits.cmp(&a.hits))
                    .then_with(|| a.host.cmp(&b.host))
            });
            hosts.truncate(8);
            AppTrafficGroup {
                process,
                total_hits,
                up_bytes: total_up,
                down_bytes: total_down,
                hosts,
            }
        })
        .collect();

    groups.sort_by(|a, b| {
        b.total_bytes()
            .cmp(&a.total_bytes())
            .then_with(|| b.total_hits.cmp(&a.total_hits))
            .then_with(|| a.process.cmp(&b.process))
    });
    groups.truncate(18);
    groups
}

fn parse_in_out_stats(rest: &str) -> (u64, u64, u64, u64) {
    // Format: `In 6.61 GB (50 KB/s), Out 1.95 GB (15 KB/s)`
    let mut in_bytes = 0u64;
    let mut in_rate = 0u64;
    let mut out_bytes = 0u64;
    let mut out_rate = 0u64;
    for part in rest.split(',') {
        let p = part.trim();
        if let Some(val) = p.strip_prefix("In ") {
            let (sz, rt) = val.split_once('(').unwrap_or((val, ""));
            in_bytes = parse_byte_size(sz);
            in_rate = parse_byte_size(rt.trim_end_matches(')'));
        } else if let Some(val) = p.strip_prefix("Out ") {
            let (sz, rt) = val.split_once('(').unwrap_or((val, ""));
            out_bytes = parse_byte_size(sz);
            out_rate = parse_byte_size(rt.trim_end_matches(')'));
        }
    }
    (in_bytes, in_rate, out_bytes, out_rate)
}

fn parse_traffic_summary(stdout: &str) -> TrafficSummary {
    let mut summary = TrafficSummary::default();
    let mut section = "";
    for raw in stdout.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(ts) = trimmed.strip_prefix("Started:") {
            summary.started_at = ts.trim().to_string();
            continue;
        }
        if trimmed == "Interfaces:" {
            section = "interfaces";
            continue;
        }
        if trimmed == "Policies:" {
            section = "policies";
            continue;
        }
        let Some((name, rest)) = trimmed.split_once(':') else {
            continue;
        };
        let name = name.trim();
        let (in_b, in_r, out_b, out_r) = parse_in_out_stats(rest);
        match section {
            "interfaces" => {
                if name != "lo0" {
                    summary.total_down_bytes = summary.total_down_bytes.saturating_add(in_b);
                    summary.total_up_bytes = summary.total_up_bytes.saturating_add(out_b);
                    summary.down_rate_bps = summary.down_rate_bps.saturating_add(in_r);
                    summary.up_rate_bps = summary.up_rate_bps.saturating_add(out_r);
                }
            }
            "policies" => {
                let sum = in_b.saturating_add(out_b);
                if name.eq_ignore_ascii_case("DIRECT") {
                    summary.direct_bytes = summary.direct_bytes.saturating_add(sum);
                } else if !name.eq_ignore_ascii_case("REJECT") {
                    summary.proxy_bytes = summary.proxy_bytes.saturating_add(sum);
                }
            }
            _ => {}
        }
    }
    summary
}

#[derive(Clone, Debug, Default)]
pub struct RecentTrafficSnapshot {
    pub groups: Vec<AppTrafficGroup>,
    pub request_count: usize,
    pub oldest_time: String,
    pub newest_time: String,
}

impl RecentTrafficSnapshot {
    pub fn time_span_label(&self) -> String {
        if self.oldest_time.is_empty() && self.newest_time.is_empty() {
            String::new()
        } else if self.oldest_time == self.newest_time || self.oldest_time.is_empty() {
            self.newest_time.clone()
        } else if self.newest_time.is_empty() {
            self.oldest_time.clone()
        } else {
            format!("{}–{}", self.oldest_time, self.newest_time)
        }
    }
}

fn extract_recent_hhmm(line: &str) -> Option<String> {
    let lb = line.find('[')?;
    let rb = line[lb + 1..].find(']')?;
    let ts = line[lb + 1..lb + 1 + rb].trim();
    // Format: `2026/12/18 18:44`
    ts.split_whitespace().last().map(str::to_string)
}

pub fn parse_recent_traffic_snapshot(stdout: &str) -> RecentTrafficSnapshot {
    let mut request_count = 0usize;
    let mut newest_time = String::new();
    let mut oldest_time = String::new();

    for line in stdout.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with('#') {
            continue;
        }
        request_count += 1;
        if let Some(hhmm) = extract_recent_hhmm(trimmed) {
            if newest_time.is_empty() {
                newest_time = hhmm.clone();
            }
            oldest_time = hhmm;
        }
    }

    RecentTrafficSnapshot {
        groups: parse_recent_traffic(stdout),
        request_count,
        oldest_time,
        newest_time,
    }
}

#[allow(dead_code)]
pub fn fetch_live_traffic() -> Vec<AppTrafficGroup> {
    fetch_live_traffic_snapshot().groups
}

pub fn fetch_live_traffic_snapshot() -> RecentTrafficSnapshot {
    if !has_surge_cli() {
        return RecentTrafficSnapshot::default();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["dump", "recent"])
        .output()
    else {
        return RecentTrafficSnapshot::default();
    };
    if !output.status.success() {
        return RecentTrafficSnapshot::default();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_recent_traffic_snapshot(&stdout)
}

pub fn fetch_traffic_summary() -> Option<TrafficSummary> {
    if !has_surge_cli() {
        return None;
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["dump", "traffic"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Some(parse_traffic_summary(&stdout))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HourlyTrafficPoint {
    pub hour: String,
    pub total_bytes: u64,
    pub direct_bytes: u64,
    pub proxied_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyTrafficStat {
    pub policy: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HourlyTrafficReport {
    pub hours: Vec<HourlyTrafficPoint>,
    pub policies: Vec<PolicyTrafficStat>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HourlySliceSummary {
    pub start_idx: usize,
    pub end_idx: usize,
    pub is_full_day: bool,
    pub ends_at_latest: bool,
    pub start_hour: String,
    pub end_hour: String,
    pub hour_count: usize,
    pub total_bytes: u64,
    pub direct_bytes: u64,
    pub proxied_bytes: u64,
    pub peak_hour: Option<HourlyTrafficPoint>,
    pub matched_window: Option<TrafficWindow>,
}

impl HourlyTrafficReport {
    pub fn slice_by_fraction(
        &self,
        start_frac: f32,
        end_frac: f32,
    ) -> Option<(Vec<HourlyTrafficPoint>, HourlySliceSummary)> {
        let n = self.hours.len();
        if n == 0 {
            return None;
        }
        let (start_idx, end_idx) = if n == 1 {
            (0, 0)
        } else {
            let denom = (n - 1) as f32;
            let lo = start_frac.min(end_frac).clamp(0.0, 1.0);
            let hi = start_frac.max(end_frac).clamp(0.0, 1.0);
            let mut s = (lo * denom).round() as usize;
            let mut e = (hi * denom).round() as usize;
            s = s.min(n - 1);
            e = e.min(n - 1);
            if s >= e {
                if e + 1 < n {
                    e = s + 1;
                } else {
                    s = e.saturating_sub(1);
                }
            }
            (s, e)
        };

        let points = self.hours[start_idx..=end_idx].to_vec();
        let is_full_day = start_idx == 0 && end_idx + 1 == n;
        let ends_at_latest = end_idx + 1 == n;
        let hour_count = end_idx - start_idx + 1;
        let total_bytes: u64 = points.iter().map(|p| p.total_bytes).sum();
        let direct_bytes: u64 = points.iter().map(|p| p.direct_bytes).sum();
        let proxied_bytes: u64 = points.iter().map(|p| p.proxied_bytes).sum();
        let peak_hour = points.iter().max_by_key(|p| p.total_bytes).cloned();
        let matched_window = if is_full_day {
            Some(TrafficWindow::Today)
        } else if ends_at_latest {
            if hour_count <= 2 {
                Some(TrafficWindow::M60)
            } else if hour_count <= 8 {
                Some(TrafficWindow::H6)
            } else if hour_count <= 14 {
                Some(TrafficWindow::H12)
            } else {
                Some(TrafficWindow::Today)
            }
        } else {
            None
        };

        let summary = HourlySliceSummary {
            start_idx,
            end_idx,
            is_full_day,
            ends_at_latest,
            start_hour: points.first().map(|p| p.hour.clone()).unwrap_or_default(),
            end_hour: points.last().map(|p| p.hour.clone()).unwrap_or_default(),
            hour_count,
            total_bytes,
            direct_bytes,
            proxied_bytes,
            peak_hour,
            matched_window,
        };
        Some((points, summary))
    }

    pub fn total_today_bytes(&self) -> u64 {
        let by_hour: u64 = self.hours.iter().map(|h| h.total_bytes).sum();
        if by_hour > 0 {
            by_hour
        } else {
            self.policies.iter().map(|p| p.bytes).sum()
        }
    }

    pub fn total_direct_bytes(&self) -> u64 {
        self.hours.iter().map(|h| h.direct_bytes).sum()
    }

    pub fn total_proxied_bytes(&self) -> u64 {
        self.hours.iter().map(|h| h.proxied_bytes).sum()
    }

    #[allow(dead_code)]
    pub fn peak_hour(&self) -> Option<&HourlyTrafficPoint> {
        self.hours.iter().max_by_key(|h| h.total_bytes)
    }

    pub fn top_policies_grouped(&self, max_slices: usize) -> Vec<PolicyTrafficStat> {
        let mut sorted: Vec<PolicyTrafficStat> = self
            .policies
            .iter()
            .filter(|p| p.bytes > 0)
            .cloned()
            .collect();
        sorted.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.policy.cmp(&b.policy)));
        if max_slices == 0 {
            return Vec::new();
        }
        if sorted.len() <= max_slices {
            return sorted;
        }
        let keep = max_slices.saturating_sub(1);
        let other_bytes: u64 = sorted[keep..].iter().map(|p| p.bytes).sum();
        sorted.truncate(keep);
        if other_bytes > 0 {
            sorted.push(PolicyTrafficStat {
                policy: "其他节点".to_string(),
                bytes: other_bytes,
            });
        }
        sorted
    }
}

pub fn parse_hourly_traffic(stdout: &str) -> HourlyTrafficReport {
    let mut report = HourlyTrafficReport::default();
    let mut section = "";
    for raw in stdout.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("Today by hour") {
            section = "hour";
            continue;
        }
        if trimmed.starts_with("Today by policy") {
            section = "policy";
            continue;
        }
        match section {
            "hour" => {
                // Format: `00:00  Total 201.6 MB, DIRECT 5.4 MB, Proxied 196.3 MB`
                let Some((hour, rest)) = trimmed.split_once(char::is_whitespace) else {
                    continue;
                };
                if !hour.contains(':') {
                    continue;
                }
                let mut total_bytes = 0u64;
                let mut direct_bytes = 0u64;
                let mut proxied_bytes = 0u64;
                for part in rest.split(',') {
                    let p = part.trim();
                    if let Some(val) = p.strip_prefix("Total ") {
                        total_bytes = parse_byte_size(val);
                    } else if let Some(val) = p.strip_prefix("DIRECT ") {
                        direct_bytes = parse_byte_size(val);
                    } else if let Some(val) = p.strip_prefix("Proxied ") {
                        proxied_bytes = parse_byte_size(val);
                    }
                }
                report.hours.push(HourlyTrafficPoint {
                    hour: hour.trim().to_string(),
                    total_bytes,
                    direct_bytes,
                    proxied_bytes,
                });
            }
            "policy" => {
                // Format: `🇭🇰 香港 01丨1x HK: 2.16 GB`
                let Some((policy, size_str)) = trimmed.rsplit_once(':') else {
                    continue;
                };
                let policy = policy.trim();
                let bytes = parse_byte_size(size_str);
                if !policy.is_empty() && bytes > 0 {
                    report.policies.push(PolicyTrafficStat {
                        policy: policy.to_string(),
                        bytes,
                    });
                }
            }
            _ => {}
        }
    }
    report
}

pub fn fetch_hourly_traffic() -> Option<HourlyTrafficReport> {
    if !has_surge_cli() {
        return None;
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["dump", "traffic-stat-hourly"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let report = parse_hourly_traffic(&stdout);
    if report.hours.is_empty() && report.policies.is_empty() {
        None
    } else {
        Some(report)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrafficWindow {
    M5 = 0,
    M15 = 1,
    M60 = 2,
    H6 = 3,
    H12 = 4,
    H24 = 5,
    Today = 6,
    ThisMonth = 7,
}

#[allow(dead_code)]
impl TrafficWindow {
    pub const ALL: [TrafficWindow; 8] = [
        TrafficWindow::M5,
        TrafficWindow::M15,
        TrafficWindow::M60,
        TrafficWindow::H6,
        TrafficWindow::H12,
        TrafficWindow::H24,
        TrafficWindow::Today,
        TrafficWindow::ThisMonth,
    ];

    pub fn from_index(idx: usize) -> Self {
        Self::ALL[idx.min(Self::ALL.len() - 1)]
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn short_label(self) -> &'static str {
        match self {
            TrafficWindow::M5 => "5分钟",
            TrafficWindow::M15 => "15分钟",
            TrafficWindow::M60 => "1小时",
            TrafficWindow::H6 => "6小时",
            TrafficWindow::H12 => "12小时",
            TrafficWindow::H24 => "24小时",
            TrafficWindow::Today => "今日",
            TrafficWindow::ThisMonth => "本月",
        }
    }

    pub fn title_label(self) -> &'static str {
        match self {
            TrafficWindow::M5 => "近 5 分钟",
            TrafficWindow::M15 => "近 15 分钟",
            TrafficWindow::M60 => "近 1 小时",
            TrafficWindow::H6 => "近 6 小时",
            TrafficWindow::H12 => "近 12 小时",
            TrafficWindow::H24 => "近 24 小时",
            TrafficWindow::Today => "今日累计",
            TrafficWindow::ThisMonth => "本月累计",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowPair {
    pub down: u64,
    pub up: u64,
}

impl WindowPair {
    pub fn total(self) -> u64 {
        self.down.saturating_add(self.up)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowCounters {
    pub buckets: [WindowPair; 8],
    pub last_month: WindowPair,
    pub total_down: u64,
    pub total_up: u64,
}

impl WindowCounters {
    pub fn get(&self, w: TrafficWindow) -> WindowPair {
        self.buckets[w.index()]
    }

    fn add_field(&mut self, is_in: bool, key: &str, bytes: u64) {
        let slot = match key {
            "m5" => Some(0),
            "m15" => Some(1),
            "m60" => Some(2),
            "h6" => Some(3),
            "h12" => Some(4),
            "h24" => Some(5),
            "today" => Some(6),
            "thisMonth" => Some(7),
            "lastMonth" => {
                if is_in {
                    self.last_month.down = self.last_month.down.saturating_add(bytes);
                } else {
                    self.last_month.up = self.last_month.up.saturating_add(bytes);
                }
                return;
            }
            "total" => {
                if is_in {
                    self.total_down = self.total_down.saturating_add(bytes);
                } else {
                    self.total_up = self.total_up.saturating_add(bytes);
                }
                return;
            }
            _ => None,
        };
        if let Some(i) = slot {
            if is_in {
                self.buckets[i].down = self.buckets[i].down.saturating_add(bytes);
            } else {
                self.buckets[i].up = self.buckets[i].up.saturating_add(bytes);
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TrafficStatDb {
    pub global: WindowCounters,
    pub policies: Vec<(String, WindowCounters)>,
    pub processes: Vec<(String, WindowCounters)>,
}

impl TrafficStatDb {
    pub fn is_empty(&self) -> bool {
        self.global.total_down == 0
            && self.global.total_up == 0
            && self.policies.is_empty()
            && self.processes.is_empty()
    }

    pub fn global_pair(&self, w: TrafficWindow) -> WindowPair {
        self.global.get(w)
    }

    pub fn direct_vs_proxy(&self, w: TrafficWindow) -> (u64, u64) {
        let mut direct = 0u64;
        let mut proxy = 0u64;
        for (name, c) in &self.policies {
            let sum = c.get(w).total();
            if sum == 0 {
                continue;
            }
            if name.eq_ignore_ascii_case("DIRECT") {
                direct = direct.saturating_add(sum);
            } else if !name.eq_ignore_ascii_case("REJECT") {
                proxy = proxy.saturating_add(sum);
            }
        }
        (direct, proxy)
    }

    pub fn top_policies_grouped(
        &self,
        w: TrafficWindow,
        max_slices: usize,
    ) -> (Vec<PolicyTrafficStat>, usize) {
        let mut items: Vec<PolicyTrafficStat> = self
            .policies
            .iter()
            .filter_map(|(name, c)| {
                let bytes = c.get(w).total();
                if bytes > 0 {
                    Some(PolicyTrafficStat {
                        policy: name.clone(),
                        bytes,
                    })
                } else {
                    None
                }
            })
            .collect();
        items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.policy.cmp(&b.policy)));
        let active_count = items
            .iter()
            .filter(|p| p.bytes >= 4096)
            .count()
            .max(items.len().min(1));
        if max_slices == 0 {
            return (Vec::new(), active_count);
        }
        if items.len() <= max_slices {
            return (items, active_count);
        }
        let keep = max_slices.saturating_sub(1);
        let other_bytes: u64 = items[keep..].iter().map(|p| p.bytes).sum();
        items.truncate(keep);
        if other_bytes > 0 {
            items.push(PolicyTrafficStat {
                policy: "其他节点".to_string(),
                bytes: other_bytes,
            });
        }
        (items, active_count)
    }

    pub fn top_processes(
        &self,
        w: TrafficWindow,
        limit: usize,
    ) -> (Vec<(String, WindowPair)>, usize, u64) {
        let mut items: Vec<(String, WindowPair)> = self
            .processes
            .iter()
            .filter_map(|(name, c)| {
                let pair = c.get(w);
                if pair.total() > 0 {
                    Some((name.clone(), pair))
                } else {
                    None
                }
            })
            .collect();
        items.sort_by(|a, b| b.1.total().cmp(&a.1.total()).then_with(|| a.0.cmp(&b.0)));
        let app_count = items.len();
        let total_bytes: u64 = items.iter().map(|(_, p)| p.total()).sum();
        items.truncate(limit);
        (items, app_count, total_bytes)
    }
}

pub fn parse_traffic_stat_db(stdout: &str) -> TrafficStatDb {
    enum Target {
        None,
        Global(bool),
        Policy(String, bool),
        Process(String, bool),
    }

    let mut global = WindowCounters::default();
    let mut policies_map: HashMap<String, WindowCounters> = HashMap::new();
    let mut processes_map: HashMap<String, WindowCounters> = HashMap::new();
    let mut cur = Target::None;

    for raw in stdout.lines() {
        if raw.trim().is_empty() {
            continue;
        }
        if !raw.starts_with(' ') {
            let header = raw.trim();
            if header == "GLOBAL::IN:" {
                cur = Target::Global(true);
            } else if header == "GLOBAL::OUT:" {
                cur = Target::Global(false);
            } else if let Some(rest) = header.strip_prefix("PROCESS::") {
                if let Some(name) = rest.strip_suffix("::IN:") {
                    cur = Target::Process(name.trim().to_string(), true);
                } else if let Some(name) = rest.strip_suffix("::OUT:") {
                    cur = Target::Process(name.trim().to_string(), false);
                } else {
                    cur = Target::None;
                }
            } else if let Some((left, right)) = header.split_once(" [POLICY-NAME::") {
                if right.ends_with("::IN]:") {
                    cur = Target::Policy(left.trim().to_string(), true);
                } else if right.ends_with("::OUT]:") {
                    cur = Target::Policy(left.trim().to_string(), false);
                } else {
                    cur = Target::None;
                }
            } else {
                cur = Target::None;
            }
            continue;
        }

        let Some((key, val)) = raw.trim().split_once(':') else {
            continue;
        };
        let bytes = parse_byte_size(val);
        let key = key.trim();
        match &cur {
            Target::None => {}
            Target::Global(is_in) => global.add_field(*is_in, key, bytes),
            Target::Policy(name, is_in) => {
                policies_map
                    .entry(name.clone())
                    .or_default()
                    .add_field(*is_in, key, bytes);
            }
            Target::Process(name, is_in) => {
                processes_map
                    .entry(name.clone())
                    .or_default()
                    .add_field(*is_in, key, bytes);
            }
        }
    }

    TrafficStatDb {
        global,
        policies: policies_map.into_iter().collect(),
        processes: processes_map.into_iter().collect(),
    }
}

pub fn fetch_traffic_stat_db() -> TrafficStatDb {
    if !has_surge_cli() {
        return TrafficStatDb::default();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["dump", "traffic-stat"])
        .output()
    else {
        return TrafficStatDb::default();
    };
    if !output.status.success() {
        return TrafficStatDb::default();
    }
    parse_traffic_stat_db(&String::from_utf8_lossy(&output.stdout))
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalTrafficPeriods {
    pub m5_down: u64,
    pub m5_up: u64,
    pub m60_down: u64,
    pub m60_up: u64,
    pub h24_down: u64,
    pub h24_up: u64,
    pub today_down: u64,
    pub today_up: u64,
    pub month_down: u64,
    pub month_up: u64,
    pub total_down: u64,
    pub total_up: u64,
}

#[allow(dead_code)]
impl GlobalTrafficPeriods {
    pub fn m5_total(&self) -> u64 {
        self.m5_down.saturating_add(self.m5_up)
    }

    pub fn m60_total(&self) -> u64 {
        self.m60_down.saturating_add(self.m60_up)
    }

    pub fn today_total(&self) -> u64 {
        self.today_down.saturating_add(self.today_up)
    }

    pub fn month_total(&self) -> u64 {
        self.month_down.saturating_add(self.month_up)
    }
}

#[allow(dead_code)]
pub fn parse_global_traffic_periods(stdout: &str) -> Option<GlobalTrafficPeriods> {
    let mut out = GlobalTrafficPeriods::default();
    let mut dir = "";
    let mut seen_any = false;
    for raw in stdout.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("GLOBAL::IN:") {
            dir = "in";
            seen_any = true;
            continue;
        }
        if line.starts_with("GLOBAL::OUT:") {
            dir = "out";
            seen_any = true;
            continue;
        }
        let Some((key, val)) = line.split_once(':') else {
            continue;
        };
        let bytes = parse_byte_size(val);
        match (dir, key.trim()) {
            ("in", "m5") => out.m5_down = bytes,
            ("out", "m5") => out.m5_up = bytes,
            ("in", "m60") => out.m60_down = bytes,
            ("out", "m60") => out.m60_up = bytes,
            ("in", "h24") => out.h24_down = bytes,
            ("out", "h24") => out.h24_up = bytes,
            ("in", "today") => out.today_down = bytes,
            ("out", "today") => out.today_up = bytes,
            ("in", "thisMonth") => out.month_down = bytes,
            ("out", "thisMonth") => out.month_up = bytes,
            ("in", "total") => out.total_down = bytes,
            ("out", "total") => out.total_up = bytes,
            _ => {}
        }
    }
    if seen_any { Some(out) } else { None }
}

#[allow(dead_code)]
pub fn fetch_global_traffic_periods() -> Option<GlobalTrafficPeriods> {
    if !has_surge_cli() {
        return None;
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["dump", "traffic-stat", "GLOBAL"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_global_traffic_periods(&String::from_utf8_lossy(&output.stdout))
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct ProcessTrafficBreakdown {
    pub today: Vec<AppTrafficGroup>,
    pub month: Vec<AppTrafficGroup>,
    pub today_app_count: usize,
    pub month_app_count: usize,
    pub today_total_bytes: u64,
    pub month_total_bytes: u64,
}

pub fn display_process_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return "未知进程".to_string();
    }
    if let Some(pos) = trimmed.rfind('/') {
        let base = &trimmed[pos + 1..];
        let clean = base.strip_suffix(".app").unwrap_or(base);
        if clean.eq_ignore_ascii_case("node") && trimmed.to_lowercase().contains("raycast") {
            return "node (Raycast)".to_string();
        }
        return clean.to_string();
    }
    trimmed.strip_suffix(".app").unwrap_or(trimmed).to_string()
}

pub fn rule_process_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.ends_with(".app/") || trimmed.ends_with(".app") {
        let mut s = trimmed.to_string();
        if !s.ends_with('/') {
            s.push('/');
        }
        return s;
    }
    if let Some(pos) = trimmed.rfind('/') {
        return trimmed[pos + 1..].to_string();
    }
    trimmed.to_string()
}

fn parse_up_down_pair(rest: &str) -> (u64, u64) {
    let mut up = 0u64;
    let mut down = 0u64;
    for part in rest.split(',') {
        let p = part.trim();
        if let Some(v) = p.strip_prefix("Up ") {
            up = parse_byte_size(v);
        } else if let Some(v) = p.strip_prefix("Down ") {
            down = parse_byte_size(v);
        }
    }
    (up, down)
}

fn build_breakdown_groups(
    raw_map: HashMap<String, HashMap<String, (u64, u64)>>,
) -> (Vec<AppTrafficGroup>, usize, u64) {
    let mut groups: Vec<AppTrafficGroup> = raw_map
        .into_iter()
        .filter_map(|(process, host_map)| {
            let mut total_up = 0u64;
            let mut total_down = 0u64;
            let mut hosts: Vec<HostTrafficStat> = host_map
                .into_iter()
                .filter_map(|(host, (up, down))| {
                    let sum = up.saturating_add(down);
                    if sum == 0 {
                        return None;
                    }
                    total_up = total_up.saturating_add(up);
                    total_down = total_down.saturating_add(down);
                    Some(HostTrafficStat {
                        host,
                        hits: 0,
                        up_bytes: up,
                        down_bytes: down,
                    })
                })
                .collect();
            let total = total_up.saturating_add(total_down);
            if total == 0 {
                return None;
            }
            hosts.sort_by(|a, b| {
                b.total_bytes()
                    .cmp(&a.total_bytes())
                    .then_with(|| a.host.cmp(&b.host))
            });
            hosts.truncate(8);
            Some(AppTrafficGroup {
                process,
                total_hits: 0,
                up_bytes: total_up,
                down_bytes: total_down,
                hosts,
            })
        })
        .collect();

    groups.sort_by(|a, b| {
        b.total_bytes()
            .cmp(&a.total_bytes())
            .then_with(|| a.process.cmp(&b.process))
    });
    let app_count = groups.len();
    let total_bytes: u64 = groups.iter().map(|g| g.total_bytes()).sum();
    groups.truncate(24);
    (groups, app_count, total_bytes)
}

pub fn parse_process_host_breakdown(stdout: &str) -> ProcessTrafficBreakdown {
    let mut today_map: HashMap<String, HashMap<String, (u64, u64)>> = HashMap::new();
    let mut month_map: HashMap<String, HashMap<String, (u64, u64)>> = HashMap::new();
    let mut cur_process = String::new();
    let mut cur_host = String::new();

    for raw in stdout.lines() {
        if raw.trim().is_empty() {
            continue;
        }
        if !raw.starts_with(' ') {
            if let Some(p) = raw.trim().strip_suffix(':') {
                cur_process = p.trim().to_string();
                cur_host.clear();
            }
            continue;
        }
        if raw.starts_with("  ") && !raw.starts_with("    ") {
            if let Some(h) = raw.trim().strip_suffix(':') {
                cur_host = h.trim().to_string();
            }
            continue;
        }
        if cur_process.is_empty() || cur_host.is_empty() {
            continue;
        }
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("Today:") {
            let (up, down) = parse_up_down_pair(rest);
            if up > 0 || down > 0 {
                let entry = today_map
                    .entry(cur_process.clone())
                    .or_default()
                    .entry(cur_host.clone())
                    .or_insert((0, 0));
                entry.0 = entry.0.saturating_add(up);
                entry.1 = entry.1.saturating_add(down);
            }
        } else if let Some(rest) = trimmed.strip_prefix("This month:") {
            let (up, down) = parse_up_down_pair(rest);
            if up > 0 || down > 0 {
                let entry = month_map
                    .entry(cur_process.clone())
                    .or_default()
                    .entry(cur_host.clone())
                    .or_insert((0, 0));
                entry.0 = entry.0.saturating_add(up);
                entry.1 = entry.1.saturating_add(down);
            }
        }
    }

    let (today, today_app_count, today_total_bytes) = build_breakdown_groups(today_map);
    let (month, month_app_count, month_total_bytes) = build_breakdown_groups(month_map);

    ProcessTrafficBreakdown {
        today,
        month,
        today_app_count,
        month_app_count,
        today_total_bytes,
        month_total_bytes,
    }
}

pub fn fetch_process_host_breakdown() -> ProcessTrafficBreakdown {
    if !has_surge_cli() {
        return ProcessTrafficBreakdown::default();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["dump", "traffic-stat-breakdown", "process", "host"])
        .output()
    else {
        return ProcessTrafficBreakdown::default();
    };
    if !output.status.success() {
        return ProcessTrafficBreakdown::default();
    }
    parse_process_host_breakdown(&String::from_utf8_lossy(&output.stdout))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DnsLatencyReport {
    pub samples_ms: Vec<u32>,
    pub min_ms: u32,
    pub median_ms: u32,
    pub max_ms: u32,
    pub avg_ms: u32,
}

pub fn parse_dns_latency(stdout: &str) -> Option<DnsLatencyReport> {
    let mut samples_ms = Vec::new();
    let mut min_ms = None;
    let mut median_ms = None;
    let mut max_ms = None;
    let mut avg_ms = None;

    for raw in stdout.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((_, rest)) = trimmed.split_once(':') {
            if trimmed.starts_with("Recent DNS lookups") {
                for item in rest.split(',') {
                    if let Ok(v) = item.trim().parse::<u32>() {
                        samples_ms.push(v);
                    }
                }
                continue;
            }
        }
        if trimmed.starts_with("Min ") {
            for part in trimmed.split(',') {
                let p = part.trim();
                let parse_num =
                    |s: &str| s.trim().trim_end_matches("ms").trim().parse::<u32>().ok();
                if let Some(rest) = p.strip_prefix("Min ") {
                    min_ms = parse_num(rest);
                } else if let Some(rest) = p.strip_prefix("median ") {
                    median_ms = parse_num(rest);
                } else if let Some(rest) = p.strip_prefix("max ") {
                    max_ms = parse_num(rest);
                } else if let Some(rest) = p.strip_prefix("average ") {
                    avg_ms = parse_num(rest);
                }
            }
        }
    }

    if samples_ms.is_empty() {
        return None;
    }

    let mut sorted = samples_ms.clone();
    sorted.sort_unstable();
    let calc_min = *sorted.first().unwrap_or(&0);
    let calc_max = *sorted.last().unwrap_or(&0);
    let calc_median = sorted[sorted.len() / 2];
    let calc_avg =
        (samples_ms.iter().map(|&v| v as u64).sum::<u64>() / samples_ms.len() as u64) as u32;

    Some(DnsLatencyReport {
        samples_ms,
        min_ms: min_ms.unwrap_or(calc_min),
        median_ms: median_ms.unwrap_or(calc_median),
        max_ms: max_ms.unwrap_or(calc_max),
        avg_ms: avg_ms.unwrap_or(calc_avg),
    })
}

pub fn fetch_dns_latency() -> Option<DnsLatencyReport> {
    if !has_surge_cli() {
        return None;
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["dump", "dns-lookup-times"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_dns_latency(&stdout)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleUsageStat {
    pub rule_type: Option<RuleType>,
    pub value: String,
    pub raw_rule: String,
    pub hits: u64,
}

pub fn parse_rule_usage(stdout: &str) -> Vec<RuleUsageStat> {
    let mut out = Vec::new();
    for raw in stdout.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("Rule usage") {
            continue;
        }
        let Some((count_str, rest)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        let Ok(hits) = count_str.trim().parse::<u64>() else {
            continue;
        };
        let raw_rule = rest.trim();
        if raw_rule.is_empty() {
            continue;
        }
        let (rule_type, value) = match raw_rule.split_once(',') {
            Some((kind, val)) => (
                RuleType::from_surge_keyword(kind),
                val.trim().trim_matches('"').to_string(),
            ),
            None => (None, raw_rule.to_string()),
        };
        out.push(RuleUsageStat {
            rule_type,
            value,
            raw_rule: raw_rule.to_string(),
            hits,
        });
    }
    out.sort_by(|a, b| {
        b.hits
            .cmp(&a.hits)
            .then_with(|| a.raw_rule.cmp(&b.raw_rule))
    });
    out
}

pub fn fetch_rule_usage() -> Vec<RuleUsageStat> {
    if !has_surge_cli() {
        return Vec::new();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["dump", "rule-usage"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_rule_usage(&stdout)
}

#[allow(dead_code)]
pub fn match_rule_hits(usage: &[RuleUsageStat], rule: &OverrideRule) -> u64 {
    let target = rule.value.trim().trim_end_matches('/').to_lowercase();
    if target.is_empty() {
        return 0;
    }
    usage
        .iter()
        .filter(|u| {
            u.rule_type == Some(rule.rule_type)
                && u.value.trim().trim_end_matches('/').to_lowercase() == target
        })
        .map(|u| u.hits)
        .sum()
}

pub fn build_rule_hits_index(usage: &[RuleUsageStat]) -> HashMap<(RuleType, String), u64> {
    let mut map = HashMap::with_capacity(usage.len());
    for u in usage {
        let Some(rt) = u.rule_type else {
            continue;
        };
        let key = u.value.trim().trim_end_matches('/').to_lowercase();
        if !key.is_empty() {
            *map.entry((rt, key)).or_insert(0) += u.hits;
        }
    }
    map
}

#[derive(Clone, Debug)]
pub struct BackupEntry {
    pub name: String,
    pub path: PathBuf,
    pub file_count: usize,
}

pub fn list_backups() -> Vec<BackupEntry> {
    let dirs = [
        support().join("backups"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("backups"),
    ];
    let mut list = Vec::new();
    for dir in dirs {
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let name = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("backup")
                        .to_string();
                    let file_count = fs::read_dir(&p).map(|rd| rd.count()).unwrap_or(0);
                    list.push(BackupEntry {
                        name,
                        path: p,
                        file_count,
                    });
                }
            }
        }
    }
    list.sort_by(|a, b| b.name.cmp(&a.name));
    list
}

pub fn create_surge_backup() -> Result<String, String> {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    let src = PathBuf::from(&home).join("Library/Application Support/Surge/Profiles");
    if !src.is_dir() {
        return Err("未找到 Surge Profiles 目录".to_string());
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let name = format!("Profiles_snapshot_{ts}");
    let dst = support().join("backups").join(&name);
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&dst)
        .map_err(|e| e.to_string())?;

    let status = Command::new("cp")
        .arg("-R")
        .arg(format!("{}/", src.display()))
        .arg(&dst)
        .status()
        .map_err(|e| format!("复制备份失败: {e}"))?;

    if status.success() {
        Ok(name)
    } else {
        Err("cp 命令执行失败".to_string())
    }
}

fn extract_host(raw: &str) -> String {
    let text = raw.trim();
    let value = if text.contains("://") {
        text.to_string()
    } else {
        format!("https://{text}")
    };
    let Ok(url) = url::Url::parse(&value) else {
        return String::new();
    };
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return String::new();
    }
    let host = url.domain().unwrap_or("").trim_end_matches('.');
    if host.len() > 253
        || host.split('.').any(|l| {
            l.is_empty()
                || l.len() > 63
                || l.starts_with('-')
                || l.ends_with('-')
                || !l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return String::new();
    }
    host.to_string()
}
pub fn rule_has_flag(extra_flags: &str, flag: &str) -> bool {
    extra_flags
        .split(',')
        .any(|part| part.trim().eq_ignore_ascii_case(flag))
}

pub fn set_rule_flag(extra_flags: &str, flag: &str, enabled: bool) -> String {
    let mut parts: Vec<String> = extra_flags
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty() && !part.eq_ignore_ascii_case(flag))
        .map(str::to_string)
        .collect();
    if enabled {
        parts.push(flag.to_string());
    }
    parts.join(",")
}

pub fn normalize_input(raw: &str, rule_type: RuleType) -> String {
    let t = raw.trim();
    if raw.chars().any(char::is_control) {
        return String::new();
    }
    if rule_type.is_app() || rule_type == RuleType::DomainKeyword {
        if t.contains([',', '#', '"', ';', '[', ']']) || t.contains("://") {
            return String::new();
        }
        return t.to_string();
    }
    extract_host(t)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum RuleType {
    DomainSuffix,
    Domain,
    DomainKeyword,
    ProcessName,
}

impl RuleType {
    pub fn as_surge_keyword(&self) -> &'static str {
        match self {
            RuleType::DomainSuffix => "DOMAIN-SUFFIX",
            RuleType::Domain => "DOMAIN",
            RuleType::DomainKeyword => "DOMAIN-KEYWORD",
            RuleType::ProcessName => "PROCESS-NAME",
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            RuleType::DomainSuffix => "域名后缀",
            RuleType::Domain => "精确域名",
            RuleType::DomainKeyword => "关键词",
            RuleType::ProcessName => "App 进程",
        }
    }

    #[allow(dead_code)]
    pub fn badge_label(&self) -> &'static str {
        match self {
            RuleType::DomainSuffix => "域名",
            RuleType::Domain => "精确",
            RuleType::DomainKeyword => "关键词",
            RuleType::ProcessName => "App",
        }
    }

    pub fn is_app(&self) -> bool {
        matches!(self, RuleType::ProcessName)
    }

    pub fn from_surge_keyword(s: &str) -> Option<Self> {
        match s.trim().to_uppercase().as_str() {
            "DOMAIN-SUFFIX" => Some(RuleType::DomainSuffix),
            "DOMAIN" => Some(RuleType::Domain),
            "DOMAIN-KEYWORD" => Some(RuleType::DomainKeyword),
            "PROCESS-NAME" => Some(RuleType::ProcessName),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OverrideRule {
    pub id: u64,
    pub rule_type: RuleType,
    pub value: String,
    pub group: String,
    pub extra_flags: String,
    pub enabled: bool,
    pub note: String,
}

#[derive(Clone, Debug)]
pub enum ChangeItem {
    Added {
        value: String,
        group: String,
    },
    Modified {
        value: String,
        from: String,
        to: String,
    },
    Removed {
        value: String,
        group: String,
    },
    Toggled {
        value: String,
        enabled: bool,
    },
    Updated {
        value: String,
        detail: String,
    },
}

pub struct ServiceBundle {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub rules: &'static [(RuleType, &'static str)],
}

pub const SERVICE_BUNDLES: &[ServiceBundle] = &[
    ServiceBundle {
        id: "claude",
        name: "Claude 全家桶",
        desc: "claude.ai / anthropic.com / claude.com",
        rules: &[
            (RuleType::DomainSuffix, "claude.ai"),
            (RuleType::DomainSuffix, "anthropic.com"),
            (RuleType::DomainSuffix, "claude.com"),
            (RuleType::DomainSuffix, "claudeusercontent.com"),
        ],
    },
    ServiceBundle {
        id: "openai",
        name: "OpenAI / ChatGPT",
        desc: "openai.com / chatgpt.com / oaistatic.com",
        rules: &[
            (RuleType::DomainSuffix, "openai.com"),
            (RuleType::DomainSuffix, "chatgpt.com"),
            (RuleType::DomainSuffix, "oaistatic.com"),
            (RuleType::DomainSuffix, "oaiusercontent.com"),
        ],
    },
    ServiceBundle {
        id: "github",
        name: "GitHub 全家桶",
        desc: "github.com / githubusercontent.com / githubassets.com",
        rules: &[
            (RuleType::DomainSuffix, "github.com"),
            (RuleType::DomainSuffix, "githubusercontent.com"),
            (RuleType::DomainSuffix, "githubassets.com"),
        ],
    },
    ServiceBundle {
        id: "gemini",
        name: "Gemini / AI Studio",
        desc: "gemini.google.com / aistudio.google.com / googleapis",
        rules: &[
            (RuleType::DomainSuffix, "gemini.google.com"),
            (RuleType::DomainSuffix, "aistudio.google.com"),
            (RuleType::DomainSuffix, "generativelanguage.googleapis.com"),
        ],
    },
    ServiceBundle {
        id: "cursor",
        name: "Cursor IDE",
        desc: "Cursor App / cursor.sh / cursor.com",
        rules: &[
            (RuleType::ProcessName, "/Applications/Cursor.app/"),
            (RuleType::DomainSuffix, "cursor.sh"),
            (RuleType::DomainSuffix, "cursor.com"),
        ],
    },
];

#[derive(Clone, Debug)]
pub struct SurgeWorkspace {
    pub active_profile_name: String,
    pub is_draft_mode: bool,
    pub error: Option<String>,
    draft: Option<draft::Draft>,
    pub groups: Vec<PolicyGroup>,
    pub baseline_rules: Vec<OverrideRule>,
    pub rules: Vec<OverrideRule>,
    pub next_id: u64,
    pub history: Vec<Vec<OverrideRule>>,
}

impl SurgeWorkspace {
    pub fn load() -> Self {
        let active_profile_name = get_live_active_profile_name().unwrap_or_default();
        let groups = get_live_policy_groups();

        let root = support();
        let profiles = root.parent().unwrap().join("Surge/Profiles");
        let mut w = Self::from_profile(active_profile_name, groups, &profiles, &root);
        if w.active_profile_name == "AI - DNS Proxy"
            && w.error.is_none()
            && !root
                .join(format!("{}.draft.json", w.active_profile_name))
                .exists()
        {
            match w.ready_for_live() {
                Ok(()) => w.is_draft_mode = false,
                Err(e) => w.error = Some(format!("只读 · {e}")),
            }
        }
        w
    }

    pub fn compute_changes(&self) -> Vec<ChangeItem> {
        self.compute_changes_against(&self.baseline_rules)
    }

    pub fn compute_changes_against(&self, base_rules: &[OverrideRule]) -> Vec<ChangeItem> {
        let mut changes = Vec::new();
        let base_map: HashMap<(String, String), &OverrideRule> = base_rules
            .iter()
            .map(|r| {
                (
                    (
                        r.rule_type.as_surge_keyword().to_string(),
                        r.value.to_lowercase(),
                    ),
                    r,
                )
            })
            .collect();
        let cur_map: HashMap<(String, String), &OverrideRule> = self
            .rules
            .iter()
            .map(|r| {
                (
                    (
                        r.rule_type.as_surge_keyword().to_string(),
                        r.value.to_lowercase(),
                    ),
                    r,
                )
            })
            .collect();

        for r in &self.rules {
            let key = (
                r.rule_type.as_surge_keyword().to_string(),
                r.value.to_lowercase(),
            );
            match base_map.get(&key) {
                None => changes.push(ChangeItem::Added {
                    value: r.value.clone(),
                    group: r.group.clone(),
                }),
                Some(old) => {
                    if old.group != r.group {
                        changes.push(ChangeItem::Modified {
                            value: r.value.clone(),
                            from: old.group.clone(),
                            to: r.group.clone(),
                        });
                    }
                    if old.enabled != r.enabled {
                        changes.push(ChangeItem::Toggled {
                            value: r.value.clone(),
                            enabled: r.enabled,
                        });
                    }
                    if old.extra_flags != r.extra_flags || old.note != r.note {
                        let mut details = Vec::new();
                        if old.extra_flags != r.extra_flags {
                            let from = if old.extra_flags.is_empty() {
                                "无"
                            } else {
                                &old.extra_flags
                            };
                            let to = if r.extra_flags.is_empty() {
                                "无"
                            } else {
                                &r.extra_flags
                            };
                            details.push(format!("参数 {from} → {to}"));
                        }
                        if old.note != r.note {
                            details.push("备注已更新".to_string());
                        }
                        changes.push(ChangeItem::Updated {
                            value: r.value.clone(),
                            detail: details.join(" · "),
                        });
                    }
                }
            }
        }

        for old in base_rules {
            let key = (
                old.rule_type.as_surge_keyword().to_string(),
                old.value.to_lowercase(),
            );
            if !cur_map.contains_key(&key) {
                changes.push(ChangeItem::Removed {
                    value: old.value.clone(),
                    group: old.group.clone(),
                });
            }
        }

        changes
    }

    pub fn push_history(&mut self) {
        self.history.push(self.rules.clone());
        if self.history.len() > 30 {
            self.history.remove(0);
        }
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.history.pop() {
            self.rules = prev;
            true
        } else {
            false
        }
    }

    pub fn find_active_override(&self, value: &str, rule_type: RuleType) -> Option<&OverrideRule> {
        let needle = normalize_input(value, rule_type).to_lowercase();
        if needle.is_empty() {
            return None;
        }
        self.rules.iter().find(|r| {
            if !r.enabled {
                return false;
            }
            let rv = r.value.trim_matches('"').to_lowercase();
            if (r.rule_type == rule_type
                || (!rule_type.is_app() && r.rule_type == RuleType::Domain))
                && rv == needle
            {
                return true;
            }
            if r.rule_type == RuleType::DomainSuffix
                && !rule_type.is_app()
                && (needle == rv || needle.ends_with(&format!(".{rv}")))
            {
                return true;
            }
            if r.rule_type == RuleType::DomainKeyword && !rule_type.is_app() && needle.contains(&rv)
            {
                return true;
            }
            false
        })
    }

    pub fn upsert_rule(
        &mut self,
        raw_value: &str,
        rule_type: RuleType,
        group: &str,
        note: &str,
    ) -> String {
        let clean = normalize_input(raw_value, rule_type);
        if clean.is_empty() {
            return String::new();
        }
        self.push_history();
        self.upsert_rule_no_history(&clean, rule_type, group, note);
        clean
    }

    pub fn upsert_rule_with_options(
        &mut self,
        raw_value: &str,
        rule_type: RuleType,
        group: &str,
        extra_flags: &str,
        note: &str,
    ) -> Result<String, String> {
        let clean = normalize_input(raw_value, rule_type);
        if clean.is_empty() {
            return Err("请输入有效的域名、关键词或 App 路径".into());
        }
        let group = group.trim();
        if group.is_empty() || group.contains([',', '#', '\n', '\r']) {
            return Err("请选择目标策略组".into());
        }
        let note = note.trim();
        if note.contains(['\n', '\r']) {
            return Err("备注不能换行".into());
        }
        if extra_flags.contains(['\n', '\r', '#']) {
            return Err("参数格式无效".into());
        }
        let flags = extra_flags
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(",");
        self.push_history();
        if let Some(existing) = self.rules.iter_mut().find(|r| {
            r.rule_type == rule_type && r.value.trim_matches('"').eq_ignore_ascii_case(&clean)
        }) {
            existing.group = group.to_string();
            existing.enabled = true;
            existing.extra_flags = flags;
            if !note.is_empty() {
                existing.note = note.to_string();
            }
            return Ok(clean);
        }
        let id = self.next_id;
        self.next_id += 1;
        let position = self.insertion_index(&clean, rule_type);
        self.rules.insert(
            position,
            OverrideRule {
                id,
                rule_type,
                value: clean.clone(),
                group: group.to_string(),
                extra_flags: flags,
                enabled: true,
                note: if note.is_empty() {
                    if rule_type.is_app() {
                        "App 快捷分流".to_string()
                    } else {
                        "域名快捷分流".to_string()
                    }
                } else {
                    note.to_string()
                },
            },
        );
        Ok(clean)
    }

    fn upsert_rule_no_history(
        &mut self,
        clean: &str,
        rule_type: RuleType,
        group: &str,
        note: &str,
    ) {
        if let Some(existing) = self.rules.iter_mut().find(|r| {
            r.rule_type == rule_type && r.value.trim_matches('"').eq_ignore_ascii_case(clean)
        }) {
            existing.group = group.to_string();
            existing.enabled = true;
            if !note.is_empty() {
                existing.note = note.to_string();
            }
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let extra_flags = if matches!(rule_type, RuleType::DomainSuffix | RuleType::DomainKeyword) {
            "extended-matching".to_string()
        } else {
            String::new()
        };
        let position = self.insertion_index(clean, rule_type);
        self.rules.insert(
            position,
            OverrideRule {
                id,
                rule_type,
                value: clean.to_string(),
                group: group.to_string(),
                extra_flags,
                enabled: true,
                note: if note.is_empty() {
                    if rule_type.is_app() {
                        "App 快捷分流".to_string()
                    } else {
                        "域名快捷分流".to_string()
                    }
                } else {
                    note.to_string()
                },
            },
        );
    }

    pub fn apply_bundle(&mut self, bundle: &ServiceBundle, group: &str) {
        self.push_history();
        for (rt, val) in bundle.rules {
            self.upsert_rule_no_history(val, *rt, group, bundle.name);
        }
    }

    pub fn move_rule(&mut self, rule_id: u64, target_group: &str) -> Option<String> {
        let current = self.rules.iter().find(|r| r.id == rule_id)?;
        if current.group == target_group {
            return None;
        }
        let val = current.value.clone();
        self.push_history();
        if let Some(r) = self.rules.iter_mut().find(|r| r.id == rule_id) {
            r.group = target_group.to_string();
            r.enabled = true;
        }
        Some(val)
    }

    pub fn toggle_rule(&mut self, rule_id: u64) -> Option<(String, bool)> {
        let current = self.rules.iter().find(|r| r.id == rule_id)?;
        let val = current.value.clone();
        let next_state = !current.enabled;
        self.push_history();
        if let Some(r) = self.rules.iter_mut().find(|r| r.id == rule_id) {
            r.enabled = next_state;
        }
        Some((val, next_state))
    }

    pub fn delete_rule(&mut self, rule_id: u64) -> Option<String> {
        let val = self.rules.iter().find(|r| r.id == rule_id)?.value.clone();
        self.push_history();
        self.rules.retain(|r| r.id != rule_id);
        Some(val)
    }

    pub fn update_rule(
        &mut self,
        rule_id: u64,
        rule_type: RuleType,
        raw_value: &str,
        group: &str,
        extra_flags: &str,
        note: &str,
    ) -> Result<String, String> {
        let clean = normalize_input(raw_value, rule_type);
        if clean.is_empty() {
            return Err("请输入有效的匹配值".into());
        }
        let group = group.trim();
        if group.is_empty() || group.contains([',', '#', '\n', '\r']) {
            return Err("请选择有效的策略组".into());
        }
        let note = note.trim();
        if note.contains(['\n', '\r']) {
            return Err("备注不能换行".into());
        }
        if extra_flags.contains(['\n', '\r', '#']) {
            return Err("参数格式无效".into());
        }
        let flags = extra_flags
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(",");
        if self.rules.iter().any(|r| {
            r.id != rule_id
                && r.rule_type == rule_type
                && r.value
                    .trim_matches('"')
                    .eq_ignore_ascii_case(clean.trim_matches('"'))
        }) {
            return Err("已存在相同的规则".into());
        }
        let index = self
            .rules
            .iter()
            .position(|r| r.id == rule_id)
            .ok_or_else(|| "规则不存在".to_string())?;
        self.push_history();
        let rule = &mut self.rules[index];
        rule.rule_type = rule_type;
        rule.value = clean.clone();
        rule.group = group.to_string();
        rule.extra_flags = flags;
        rule.note = note.to_string();
        Ok(clean)
    }

    #[allow(dead_code)]
    pub fn update_rule_flag(
        &mut self,
        rule_id: u64,
        flag: &str,
        enabled: bool,
    ) -> Result<Option<String>, String> {
        let index = self
            .rules
            .iter()
            .position(|r| r.id == rule_id)
            .ok_or_else(|| "规则不存在".to_string())?;
        let next = set_rule_flag(&self.rules[index].extra_flags, flag, enabled);
        if next == self.rules[index].extra_flags {
            return Ok(None);
        }
        self.push_history();
        let rule = &mut self.rules[index];
        rule.extra_flags = next;
        Ok(Some(rule.value.clone()))
    }

    pub fn group_label(&self, group_id: &str) -> String {
        self.groups
            .iter()
            .find(|g| g.id == group_id)
            .map(|g| g.label.clone())
            .unwrap_or_else(|| group_id.to_string())
    }
}

fn split_surge_csv(line: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                cur.push(ch);
            }
            ',' if !in_quotes => {
                parts.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    parts
}

fn parse_sgmodule_rules(content: &str) -> Vec<OverrideRule> {
    let mut in_rules = false;
    let mut out = Vec::new();
    let mut id = 1u64;

    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_rules = line.eq_ignore_ascii_case("[Rule]");
            continue;
        }
        if !in_rules {
            continue;
        }
        let (rule_part, note) = match line.split_once(" # ") {
            Some((l, r)) => (l.trim(), r.trim().to_string()),
            None => match line.split_once('#') {
                Some((l, r)) => (l.trim(), r.trim().to_string()),
                None => (line, String::new()),
            },
        };
        let parts = split_surge_csv(rule_part);
        if parts.len() >= 3 {
            if let Some(rt) = RuleType::from_surge_keyword(&parts[0]) {
                let extra_flags = if parts.len() > 3 {
                    parts[3..].join(",")
                } else {
                    String::new()
                };
                out.push(OverrideRule {
                    id,
                    rule_type: rt,
                    value: parts[1].trim_matches('"').to_string(),
                    group: parts[2].clone(),
                    extra_flags,
                    enabled: true,
                    note,
                });
                id += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod traffic_tests {
    use super::*;

    #[test]
    fn parses_byte_sizes_and_formats_cleanly() {
        assert_eq!(parse_byte_size("306 B"), 306);
        assert_eq!(parse_byte_size("15 KB"), 15 * 1024);
        assert_eq!(parse_byte_size("50 KB/s"), 50 * 1024);
        assert_eq!(parse_byte_size("1.5 MB"), (1.5 * 1024.0 * 1024.0) as u64);
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(15 * 1024), "15.0 KB");
        assert_eq!(format_bytes(2 * 1024 * 1024), "2.0 MB");
        assert_eq!(format_rate(50 * 1024), "50.0 KB/s");
    }

    #[test]
    fn aggregates_recent_traffic_bytes_per_app_and_host() {
        let sample = "\
Recent requests:
#1 [2026/12/18 15:42] <cloudd> HTTPS gateway.icloud.com.cn:443 (Up: 4 KB, Down: 954 KB)
#2 [2026/12/18 15:42] <cloudd> HTTPS gateway.icloud.com.cn:443 (Up: 2 KB, Down: 46 KB)
#3 [2026/12/18 15:35] <WeChat> HTTPS 14.17.79.82:443 (msg-frontier.feishu.cn) (Up: 1 KB, Down: 2 KB)
";
        let snap = parse_recent_traffic_snapshot(sample);
        assert_eq!(snap.request_count, 3);
        assert_eq!(snap.time_span_label(), "15:35–15:42");
        let groups = snap.groups;
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].process, "cloudd");
        assert_eq!(groups[0].total_hits, 2);
        assert_eq!(groups[0].up_bytes, 6 * 1024);
        assert_eq!(groups[0].down_bytes, 1000 * 1024);
        assert_eq!(groups[0].hosts[0].host, "gateway.icloud.com.cn");
        assert_eq!(groups[1].process, "WeChat");
        assert_eq!(groups[1].hosts[0].host, "msg-frontier.feishu.cn");
    }

    #[test]
    fn parses_global_traffic_summary() {
        let sample = "\
Started: 2026-12-17 14:43:40 +08:00

Interfaces:
  en0: In 2.00 GB (50 KB/s), Out 512 MB (10 KB/s)
  lo0: In 31 KB (0 B/s), Out 24 KB (0 B/s)

Policies:
  DIRECT: In 1.00 GB (0 B/s), Out 100 MB (0 B/s), Tests 1 KB
  HK-01: In 1.00 GB (50 KB/s), Out 412 MB (10 KB/s), Tests 1 KB
";
        let s = parse_traffic_summary(sample);
        assert_eq!(s.down_rate_bps, 50 * 1024);
        assert_eq!(s.up_rate_bps, 10 * 1024);
        assert_eq!(s.total_down_bytes, 2 * 1024 * 1024 * 1024);
        assert_eq!(s.direct_bytes, (1024 + 100) * 1024 * 1024);
        assert_eq!(s.proxy_bytes, (1024 + 412) * 1024 * 1024);
    }

    #[test]
    fn parses_hourly_traffic_and_groups_top_policies() {
        let sample = "\
Today by hour (local time):
  09:00  Total 24.8 MB, DIRECT 1.3 MB, Proxied 23.5 MB
  10:00  Total 1.10 GB, DIRECT 54.3 MB, Proxied 1.05 GB
  11:00  Total 1.91 GB, DIRECT 1.74 GB, Proxied 169.3 MB

Today by policy:
  DIRECT: 2.27 GB
  🇭🇰 香港 01丨1x HK: 2.16 GB
  🇺🇸 美国-纽约 01丨1x US: 1.60 GB
  🇸🇬 新加坡 01: 122.9 MB
  DNS Relay US: 6.6 MB
  Node:With:Colon: 10 KB
";
        let report = parse_hourly_traffic(sample);
        assert_eq!(report.hours.len(), 3);
        assert_eq!(report.hours[0].hour, "09:00");
        assert_eq!(report.peak_hour().map(|h| h.hour.as_str()), Some("11:00"));
        assert_eq!(report.policies.len(), 6);
        assert_eq!(report.policies[5].policy, "Node:With:Colon");
        assert_eq!(report.policies[5].bytes, 10 * 1024);

        let grouped = report.top_policies_grouped(4);
        assert_eq!(grouped.len(), 4);
        assert_eq!(grouped[0].policy, "DIRECT");
        assert_eq!(grouped[3].policy, "其他节点");
    }

    #[test]
    fn parses_dns_latency_samples_and_summary() {
        let sample = "\
Recent DNS lookups (ms, oldest first): 279, 401, 353, 319, 268
Min 268 ms, median 319 ms, max 401 ms, average 344 ms
";
        let report = parse_dns_latency(sample).expect("dns latency report");
        assert_eq!(report.samples_ms, vec![279, 401, 353, 319, 268]);
        assert_eq!(report.min_ms, 268);
        assert_eq!(report.median_ms, 319);
        assert_eq!(report.max_ms, 401);
        assert_eq!(report.avg_ms, 344);
    }

    #[test]
    fn parses_rule_usage_and_matches_override_rules() {
        let sample = "\
Rule usage since the last periodic collection:
      79  RULE-SET,https://example.com/ChinaMax.list
      59  DOMAIN-SUFFIX,github.com
       7  PROCESS-NAME,/Applications/Antigravity.app/
       1  DOMAIN-KEYWORD,gemini
";
        let stats = parse_rule_usage(sample);
        assert_eq!(stats.len(), 4);
        assert_eq!(stats[0].hits, 79);
        assert_eq!(stats[0].rule_type, None);
        assert_eq!(stats[1].rule_type, Some(RuleType::DomainSuffix));
        assert_eq!(stats[1].value, "github.com");

        let r1 = OverrideRule {
            id: 1,
            rule_type: RuleType::DomainSuffix,
            value: "github.com".to_string(),
            group: "Proxy".to_string(),
            extra_flags: String::new(),
            enabled: true,
            note: String::new(),
        };
        let r2 = OverrideRule {
            id: 2,
            rule_type: RuleType::ProcessName,
            value: "/Applications/Antigravity.app".to_string(),
            group: "AI".to_string(),
            extra_flags: String::new(),
            enabled: true,
            note: String::new(),
        };
        assert_eq!(match_rule_hits(&stats, &r1), 59);
        assert_eq!(match_rule_hits(&stats, &r2), 7);
    }

    #[test]
    fn parses_global_periods_and_process_host_breakdown() {
        let global = "\
GLOBAL::IN:
  m5: 5.7 MB
  m60: 147.9 MB
  h24: 5.98 GB
  today: 5.44 GB
  thisMonth: 142.57 GB
  total: 217.31 GB
GLOBAL::OUT:
  m5: 46.6 MB
  m60: 447.3 MB
  h24: 2.58 GB
  today: 2.06 GB
  thisMonth: 36.86 GB
  total: 54.45 GB
";
        let g = parse_global_traffic_periods(global).expect("global periods");
        assert!(g.today_total() > 7 * 1024 * 1024 * 1024);
        assert!(g.month_total() > 170 * 1024 * 1024 * 1024);
        assert!(g.m60_total() > 500 * 1024 * 1024);

        let breakdown = "\
/Applications/汽水音乐.app/:
  douyinvod.com:
    Today: Up 46 KB, Down 216.9 MB
    This month: Up 318 KB, Down 1.57 GB
/Users/demo/.local/bin/agy:
  googleapis.com:
    Today: Up 500 MB, Down 600 MB
    This month: Up 1.0 GB, Down 2.0 GB
";
        let b = parse_process_host_breakdown(breakdown);
        assert_eq!(b.today_app_count, 2);
        assert_eq!(b.today[0].process, "/Users/demo/.local/bin/agy");
        assert_eq!(display_process_name(&b.today[0].process), "agy");
        assert_eq!(rule_process_value(&b.today[0].process), "agy");
        assert_eq!(display_process_name(&b.today[1].process), "汽水音乐");
        assert_eq!(
            rule_process_value(&b.today[1].process),
            "/Applications/汽水音乐.app/"
        );
    }

    #[test]
    fn parses_full_traffic_stat_db_across_all_windows() {
        let sample = "\
GLOBAL::IN:
  m5: 10 MB
  m60: 100 MB
  today: 5.0 GB
  thisMonth: 100 GB
  total: 200 GB
GLOBAL::OUT:
  m5: 5 MB
  m60: 50 MB
  today: 2.0 GB
  thisMonth: 20 GB
  total: 50 GB
DIRECT [POLICY-NAME::abc::IN]:
  m5: 4 MB
  today: 2.0 GB
DIRECT [POLICY-NAME::abc::OUT]:
  m5: 1 MB
  today: 500 MB
🇭🇰 香港 01 [POLICY-NAME::def::IN]:
  m5: 6 MB
  today: 3.0 GB
🇭🇰 香港 01 [POLICY-NAME::def::OUT]:
  m5: 4 MB
  today: 1.5 GB
PROCESS::/Applications/Doubao.app/::IN:
  m5: 8 MB
  today: 1.2 GB
PROCESS::/Applications/Doubao.app/::OUT:
  m5: 2 MB
  today: 300 MB
PROCESS::/Users/demo/.local/bin/agy::IN:
  m5: 1 MB
  today: 600 MB
PROCESS::/Users/demo/.local/bin/agy::OUT:
  m5: 4 MB
  today: 500 MB
";
        let db = parse_traffic_stat_db(sample);
        assert_eq!(db.global_pair(TrafficWindow::M5).total(), 15 * 1024 * 1024);
        assert_eq!(
            db.global_pair(TrafficWindow::Today).total(),
            7 * 1024 * 1024 * 1024
        );
        let (direct_m5, proxy_m5) = db.direct_vs_proxy(TrafficWindow::M5);
        assert_eq!(direct_m5, 5 * 1024 * 1024);
        assert_eq!(proxy_m5, 10 * 1024 * 1024);
        let (procs, count, _) = db.top_processes(TrafficWindow::M5, 10);
        assert_eq!(count, 2);
        assert_eq!(procs[0].0, "/Applications/Doubao.app/");
        assert_eq!(procs[1].0, "/Users/demo/.local/bin/agy");
    }

    #[test]
    fn slices_hourly_traffic_by_datazoom_fraction() {
        let hours: Vec<HourlyTrafficPoint> = (0..12)
            .map(|h| HourlyTrafficPoint {
                hour: format!("{h:02}:00"),
                total_bytes: (h as u64 + 1) * 100,
                direct_bytes: (h as u64 + 1) * 30,
                proxied_bytes: (h as u64 + 1) * 70,
            })
            .collect();
        let report = HourlyTrafficReport {
            hours,
            policies: Vec::new(),
        };

        let (full_pts, full_sum) = report.slice_by_fraction(0.0, 1.0).unwrap();
        assert_eq!(full_pts.len(), 12);
        assert!(full_sum.is_full_day);
        assert_eq!(full_sum.matched_window, Some(TrafficWindow::Today));

        // Middle historical slice (not ending at latest hour)
        let (mid_pts, mid_sum) = report.slice_by_fraction(0.27, 0.55).unwrap();
        assert_eq!(mid_pts.first().unwrap().hour, "03:00");
        assert_eq!(mid_pts.last().unwrap().hour, "06:00");
        assert!(!mid_sum.ends_at_latest);
        assert_eq!(mid_sum.matched_window, None);
        assert_eq!(mid_sum.total_bytes, 400 + 500 + 600 + 700);
        assert_eq!(mid_sum.direct_bytes, 120 + 150 + 180 + 210);
        assert_eq!(mid_sum.proxied_bytes, 280 + 350 + 420 + 490);

        // Trailing 6h slice anchored to latest hour
        let (tail_pts, tail_sum) = report.slice_by_fraction(0.55, 1.0).unwrap();
        assert_eq!(tail_pts.len(), 6);
        assert!(tail_sum.ends_at_latest);
        assert_eq!(tail_sum.matched_window, Some(TrafficWindow::H6));
    }
}
