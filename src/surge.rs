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

#[derive(Clone, Debug)]
pub struct AppTrafficGroup {
    pub process: String,
    pub total_hits: usize,
    pub hosts: Vec<(String, usize)>,
}

pub fn fetch_live_traffic() -> Vec<AppTrafficGroup> {
    if !has_surge_cli() {
        return Vec::new();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["dump", "recent"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut by_app: HashMap<String, HashMap<String, usize>> = HashMap::new();

    for line in stdout.lines() {
        let Some(lt) = line.find('<') else { continue };
        let Some(gt_rel) = line[lt + 1..].find('>') else {
            continue;
        };
        let process = line[lt + 1..lt + 1 + gt_rel].trim().to_string();
        if process.is_empty() {
            continue;
        }
        let after = line[lt + 1 + gt_rel + 1..].trim();
        let mut tokens = after.split_whitespace();
        let _method = tokens.next();
        let Some(raw_target) = tokens.next() else {
            continue;
        };
        let host = extract_host(raw_target);
        if host.is_empty() || host.starts_with('[') {
            continue;
        }
        *by_app.entry(process).or_default().entry(host).or_insert(0) += 1;
    }

    let mut groups: Vec<AppTrafficGroup> = by_app
        .into_iter()
        .map(|(process, host_map)| {
            let total_hits: usize = host_map.values().sum();
            let mut hosts: Vec<(String, usize)> = host_map.into_iter().collect();
            hosts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            hosts.truncate(6);
            AppTrafficGroup {
                process,
                total_hits,
                hosts,
            }
        })
        .collect();

    groups.sort_by(|a, b| {
        b.total_hits
            .cmp(&a.total_hits)
            .then_with(|| a.process.cmp(&b.process))
    });
    groups.truncate(15);
    groups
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
        let mut changes = Vec::new();
        let base_map: HashMap<(String, String), &OverrideRule> = self
            .baseline_rules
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

        for old in &self.baseline_rules {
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
