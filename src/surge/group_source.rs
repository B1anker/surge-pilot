use super::resources::{ExternalResource, ResourceSourceKind};
use super::{extract_host, fs, split_surge_csv};
use std::collections::HashSet;
use std::path::Path;

/// Target binding for a `select` policy group's node source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupSourceTarget {
    /// Aggregate all proxies via `include-all-proxies=true`.
    AllProxies,
    /// Load a specific subscription / proxy list via `policy-path=<src>`.
    PolicyPath(String),
}

/// One selectable option in the policy group subscription picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupSourceOption {
    pub label: String,
    pub target: GroupSourceTarget,
    pub badge: String,
    pub detail: String,
    pub item_count: Option<usize>,
    pub is_current: bool,
}

#[derive(Clone, Debug, Default)]
struct GroupSourceBinding {
    is_select: bool,
    include_all: bool,
    policy_path: Option<String>,
}

fn strip_inline_comment(line: &str) -> (&str, Option<&str>) {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == '#' && !in_quotes {
            return (&line[..idx], Some(line[idx..].trim_end()));
        }
    }
    (line, None)
}

fn unquote(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed)
        .to_string()
}

fn parse_rhs(rhs: &str) -> GroupSourceBinding {
    let parts = split_surge_csv(rhs);
    let is_select = parts
        .first()
        .is_some_and(|p| p.trim().eq_ignore_ascii_case("select"));
    let mut binding = GroupSourceBinding {
        is_select,
        ..Default::default()
    };
    for part in parts {
        let lower = part.trim().to_ascii_lowercase();
        if lower == "include-all-proxies=true" || lower == "include-all-proxies=1" {
            binding.include_all = true;
        } else if let Some((k, v)) = part.split_once('=') {
            let key = k.trim();
            if key.eq_ignore_ascii_case("policy-path")
                || key.eq_ignore_ascii_case("external-policy-url")
            {
                let path = unquote(v);
                if !path.is_empty() {
                    binding.policy_path = Some(path);
                }
            }
        }
    }
    binding
}

/// Locates a group's line inside `[Proxy Group]` of the given profile text.
/// Returns `(byte_start, line_len_including_eol, raw_without_eol, eol, trailing_comment, binding)`.
type GroupLineSpan = (usize, usize, String, &'static str, Option<String>, GroupSourceBinding);

fn find_group_span(text: &str, group_name: &str) -> Result<Option<GroupLineSpan>, String> {
    let mut in_proxy_group = false;
    let mut offset = 0usize;
    let mut found: Option<GroupLineSpan> = None;
    for raw in text.split_inclusive('\n') {
        let trimmed_header = raw.trim();
        if trimmed_header.starts_with('[') && trimmed_header.ends_with(']') {
            in_proxy_group = trimmed_header.eq_ignore_ascii_case("[Proxy Group]");
            offset += raw.len();
            continue;
        }
        if in_proxy_group {
            let (body_no_lf, eol) = if let Some(rest) = raw.strip_suffix("\r\n") {
                (rest, "\r\n")
            } else if let Some(rest) = raw.strip_suffix('\n') {
                (rest, "\n")
            } else {
                (raw, "")
            };
            let (code, comment) = strip_inline_comment(body_no_lf);
            let code_trimmed = code.trim();
            if !code_trimmed.is_empty() {
                if let Some((lhs, rhs)) = code.split_once('=') {
                    if lhs.trim() == group_name {
                        if found.is_some() {
                            return Err("该策略组在 [Proxy Group] 中出现多次，请在 Surge 配置中检查".into());
                        }
                        found = Some((
                            offset,
                            raw.len(),
                            body_no_lf.to_string(),
                            eol,
                            comment.map(str::to_string),
                            parse_rhs(rhs.trim()),
                        ));
                    }
                }
            }
        }
        offset += raw.len();
    }
    Ok(found)
}

fn quote_policy_path(src: &str) -> Result<String, String> {
    if src.trim().is_empty() || src.trim() != src {
        return Err("订阅路径不能为空且首尾不能含空格".into());
    }
    if src.chars().any(|c| c.is_control() || c == '"') {
        return Err("订阅路径包含引号或控制字符".into());
    }
    if src.contains(|c: char| c.is_whitespace() || c == ',' || c == '#') {
        Ok(format!("\"{src}\""))
    } else {
        Ok(src.to_string())
    }
}

pub fn render_group_source_rhs(target: &GroupSourceTarget) -> Result<String, String> {
    match target {
        GroupSourceTarget::AllProxies => Ok("select, include-all-proxies=true".to_string()),
        GroupSourceTarget::PolicyPath(src) => {
            Ok(format!("select, policy-path={}", quote_policy_path(src)?))
        }
    }
}

/// Rewrites a `select` policy group's line in `[Proxy Group]`, preserving all other bytes,
/// indentation, line endings and trailing comments.
pub fn replaced_group_source(
    profile_text: &str,
    group_name: &str,
    target: &GroupSourceTarget,
) -> Result<String, String> {
    if profile_text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("#!MANAGED-CONFIG")
    {
        return Err("托管配置不可直接修改".into());
    }
    if group_name.trim().is_empty()
        || group_name.trim() != group_name
        || group_name.contains(['=', '[', ']', '#', '\r', '\n'])
    {
        return Err("策略组名称无效".into());
    }
    let rhs = render_group_source_rhs(target)?;
    let Some((start, len, raw_body, eol, comment, binding)) =
        find_group_span(profile_text, group_name)?
    else {
        return Err("未在主配置的 [Proxy Group] 中找到该策略组（可能来自 #!include 引用文件）".into());
    };
    if !binding.is_select {
        return Err("只有手动选择（select）策略组支持切换订阅源".into());
    }
    let indent_len = raw_body.len() - raw_body.trim_start().len();
    let indent = &raw_body[..indent_len];
    let comment_suffix = comment
        .filter(|c| !c.is_empty())
        .map(|c| format!("  {c}"))
        .unwrap_or_default();
    let new_line = format!("{indent}{group_name} = {rhs}{comment_suffix}{eol}");
    let mut next = profile_text.to_string();
    next.replace_range(start..start + len, &new_line);
    Ok(next)
}

/// Appends a new `select` policy group bound to `target` at the end of `[Proxy Group]`,
/// preserving all existing bytes, comments, and line endings.
pub fn added_select_group_for_source(
    profile_text: &str,
    group_name: &str,
    target: &GroupSourceTarget,
) -> Result<String, String> {
    if profile_text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("#!MANAGED-CONFIG")
    {
        return Err("托管配置不可直接修改".into());
    }
    if group_name.trim().is_empty()
        || group_name.trim() != group_name
        || group_name.contains(['=', ',', '[', ']', '#', '\r', '\n'])
    {
        return Err("策略组名称无效（不能包含 = , # [ ] 或首尾空格）".into());
    }
    if find_group_span(profile_text, group_name)?.is_some() {
        return Err(format!("已存在同名策略组「{group_name}」"));
    }
    let rhs = render_group_source_rhs(target)?;
    let eol = if profile_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    let mut in_proxy_group = false;
    let mut found_section = false;
    let mut insert_offset = None;
    let mut last_non_empty_end = None;
    let mut offset = 0usize;

    for raw in profile_text.split_inclusive('\n') {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_proxy_group {
                insert_offset = Some(last_non_empty_end.unwrap_or(offset));
                break;
            }
            if trimmed.eq_ignore_ascii_case("[Proxy Group]") {
                in_proxy_group = true;
                found_section = true;
                last_non_empty_end = Some(offset + raw.len());
            }
        } else if in_proxy_group && !trimmed.is_empty() {
            if let Some((lhs, _)) = strip_inline_comment(trimmed).0.split_once('=') {
                if lhs.trim().eq_ignore_ascii_case(group_name) {
                    return Err(format!("已存在同名策略组「{group_name}」"));
                }
            }
            last_non_empty_end = Some(offset + raw.len());
        }
        offset += raw.len();
    }

    if !found_section {
        return Err("主配置中未找到 [Proxy Group] 段".into());
    }
    let pos = insert_offset.unwrap_or_else(|| last_non_empty_end.unwrap_or(profile_text.len()));
    let needs_leading_eol = pos > 0 && !profile_text[..pos].ends_with('\n');
    let line = if needs_leading_eol {
        format!("{eol}{group_name} = {rhs}{eol}")
    } else {
        format!("{group_name} = {rhs}{eol}")
    };
    let mut next = profile_text.to_string();
    next.insert_str(pos, &line);
    Ok(next)
}

/// Builds the deduplicated subscription source options for a policy group.
pub fn group_source_options(
    resources: &[ExternalResource],
    group_name: &str,
    profile_text: &str,
    privacy_mode: bool,
) -> Vec<GroupSourceOption> {
    let binding = find_group_span(profile_text, group_name)
        .ok()
        .flatten()
        .map(|(_, _, _, _, _, b)| b);
    let current_path = binding.as_ref().and_then(|b| b.policy_path.as_deref());
    let include_all_current = binding.as_ref().is_some_and(|b| b.include_all);

    let mut out = Vec::new();
    out.push(GroupSourceOption {
        label: "全部节点（聚合所有订阅）".to_string(),
        target: GroupSourceTarget::AllProxies,
        badge: "include-all-proxies".to_string(),
        detail: "包含 [Proxy] 下所有订阅与手动节点，节点数较多".to_string(),
        item_count: None,
        is_current: include_all_current,
    });

    let mut seen_paths = HashSet::new();
    for r in resources.iter().filter(|r| r.is_proxy_source()) {
        let src = r.raw_source.trim();
        if src.is_empty() || !seen_paths.insert(src.to_string()) {
            continue;
        }
        let badge = match r.source_kind {
            ResourceSourceKind::Include => "#!include 订阅",
            ResourceSourceKind::PolicyPath => "policy-path 订阅",
            ResourceSourceKind::LocalList => "本地节点列表",
            ResourceSourceKind::RemoteRuleset => "节点列表",
        };
        let label = if r.title.trim().is_empty() {
            default_label_for_source(src)
        } else {
            r.title.clone()
        };
        let source_display = r.display_source(privacy_mode);
        let related: Vec<&str> = r
            .bound_policies
            .iter()
            .map(|s| s.as_str())
            .filter(|g| *g != group_name)
            .collect();
        let detail = if related.is_empty() {
            source_display
        } else {
            format!("{source_display} · 关联: {}", related.join(", "))
        };
        out.push(GroupSourceOption {
            label,
            target: GroupSourceTarget::PolicyPath(src.to_string()),
            badge: badge.to_string(),
            detail,
            item_count: r.item_count,
            is_current: current_path == Some(src),
        });
    }

    if let Some(cur) = current_path {
        if !seen_paths.contains(cur) {
            out.push(GroupSourceOption {
                label: default_label_for_source(cur),
                target: GroupSourceTarget::PolicyPath(cur.to_string()),
                badge: "policy-path".to_string(),
                detail: cur.to_string(),
                item_count: None,
                is_current: true,
            });
        }
    }

    out
}

fn default_label_for_source(src: &str) -> String {
    if !src.contains("://") {
        if let Some(name) = Path::new(src).file_name().and_then(|s| s.to_str()) {
            if !name.is_empty() {
                return name.to_string();
            }
        }
    }
    let host = extract_host(src);
    if host.is_empty() {
        src.to_string()
    } else {
        host
    }
}

/// Builds the deduplicated subscription source options for a mihomo `select` policy group.
pub fn mihomo_group_source_options(
    resources: &[ExternalResource],
    group_name: &str,
    yaml_text: &str,
    privacy_mode: bool,
) -> Vec<GroupSourceOption> {
    let (include_all_current, current_providers) =
        super::mihomo::yaml::mihomo_group_source_binding(yaml_text, group_name);

    let mut out = Vec::new();
    out.push(GroupSourceOption {
        label: "全部节点（聚合所有订阅）".to_string(),
        target: GroupSourceTarget::AllProxies,
        badge: "include-all-proxies".to_string(),
        detail: "包含 proxies 与所有 proxy-providers 节点".to_string(),
        item_count: None,
        is_current: include_all_current && current_providers.is_empty(),
    });

    let mut seen = HashSet::new();
    for r in resources.iter().filter(|r| r.is_proxy_source()) {
        let Some(prov_name) = r
            .cli_key
            .clone()
            .or_else(|| r.id.strip_prefix("provider:").map(str::to_string))
        else {
            continue;
        };
        if prov_name.is_empty() || !seen.insert(prov_name.clone()) {
            continue;
        }
        let label = if r.title.trim().is_empty() {
            prov_name.clone()
        } else {
            r.title.clone()
        };
        let is_current = current_providers.len() == 1
            && current_providers[0].eq_ignore_ascii_case(&prov_name);
        out.push(GroupSourceOption {
            label,
            target: GroupSourceTarget::PolicyPath(prov_name.clone()),
            badge: "proxy-provider".to_string(),
            detail: r.display_source(privacy_mode),
            item_count: r.item_count,
            is_current,
        });
    }

    for prov in super::mihomo::yaml::extract_providers(yaml_text)
        .into_iter()
        .filter(|p| p.is_proxy)
    {
        if prov.name.is_empty() || !seen.insert(prov.name.clone()) {
            continue;
        }
        let detail = if let Some(ref url) = prov.url {
            super::format_masked_source_url(url, privacy_mode)
        } else if let Some(ref path) = prov.path {
            path.clone()
        } else {
            format!("use: [{}]", prov.name)
        };
        let is_current = current_providers.len() == 1
            && current_providers[0].eq_ignore_ascii_case(&prov.name);
        out.push(GroupSourceOption {
            label: prov.name.clone(),
            target: GroupSourceTarget::PolicyPath(prov.name),
            badge: "proxy-provider".to_string(),
            detail,
            item_count: None,
            is_current,
        });
    }

    for cur in &current_providers {
        if !seen.contains(cur) {
            out.push(GroupSourceOption {
                label: cur.clone(),
                target: GroupSourceTarget::PolicyPath(cur.clone()),
                badge: "proxy-provider".to_string(),
                detail: format!("use: [{cur}]"),
                item_count: None,
                is_current: current_providers.len() == 1,
            });
        }
    }

    out
}

/// Loads the active main profile from disk and builds source options for the picker UI.
pub fn load_group_source_options(
    active_profile_name: &str,
    group_name: &str,
    resources: &[ExternalResource],
    privacy_mode: bool,
) -> Vec<GroupSourceOption> {
    if super::is_mihomo_backend() {
        let yaml_text = fs::read_to_string(super::mihomo::config_file_path()).unwrap_or_default();
        return mihomo_group_source_options(resources, group_name, &yaml_text, privacy_mode);
    }
    let profile_text = if active_profile_name.is_empty() {
        String::new()
    } else {
        super::support()
            .parent()
            .map(|root| {
                root.join("Surge/Profiles")
                    .join(format!("{active_profile_name}.conf"))
            })
            .and_then(|p| fs::read_to_string(p).ok())
            .unwrap_or_default()
    };
    group_source_options(resources, group_name, &profile_text, privacy_mode)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surge::resources::ResourceCategory;

    fn sample_profile() -> &'static str {
        "# top comment preserved\n[Proxy]\n#!include https://a.example.com/sub\nDNS1 = ss, 1.2.3.4, 443\n[Proxy Group]\nProxy = select, include-all-proxies=true\nAds = select, Proxy, include-all-proxies=true  # keep me\n小飞象 = select, policy-path=XFX.list\nDNS Relay = fallback, DNS1\n[Rule]\nFINAL,Proxy\n"
    }

    #[test]
    fn rewrites_only_target_select_group_and_preserves_comment() {
        let next = replaced_group_source(
            sample_profile(),
            "Ads",
            &GroupSourceTarget::PolicyPath("XFX.list".into()),
        )
        .unwrap();
        assert!(next.contains("Ads = select, policy-path=XFX.list  # keep me\n"));
        assert!(next.contains("小飞象 = select, policy-path=XFX.list\n"));
        assert!(next.contains("Proxy = select, include-all-proxies=true\n"));
        assert!(next.contains("DNS Relay = fallback, DNS1\n"));
        assert!(next.contains("# top comment preserved\n"));

        let back = replaced_group_source(&next, "Ads", &GroupSourceTarget::AllProxies).unwrap();
        assert!(back.contains("Ads = select, include-all-proxies=true  # keep me\n"));

        // Fallback groups and missing groups are rejected.
        assert!(replaced_group_source(&back, "DNS Relay", &GroupSourceTarget::AllProxies).is_err());
        assert!(replaced_group_source(&back, "Ghost", &GroupSourceTarget::AllProxies).is_err());
        assert!(replaced_group_source(&back, "Ads", &GroupSourceTarget::PolicyPath("bad\n[Rule]".into())).is_err());
    }

    #[test]
    fn rejects_managed_config_and_crlf_preserved() {
        let managed = "#!MANAGED-CONFIG https://x\n[Proxy Group]\nAds = select, DIRECT\n";
        assert!(replaced_group_source(managed, "Ads", &GroupSourceTarget::AllProxies).is_err());

        let crlf = "[Proxy Group]\r\n  Ads = select, Proxy\r\n[Rule]\r\nFINAL,DIRECT\r\n";
        let next = replaced_group_source(crlf, "Ads", &GroupSourceTarget::PolicyPath("my list,1.list".into())).unwrap();
        assert_eq!(
            next,
            "[Proxy Group]\r\n  Ads = select, policy-path=\"my list,1.list\"\r\n[Rule]\r\nFINAL,DIRECT\r\n"
        );
    }

    fn proxy_resource(id: &str, kind: ResourceSourceKind, title: &str, src: &str, bound: Vec<&str>) -> ExternalResource {
        ExternalResource {
            id: id.into(),
            cli_key: None,
            category: ResourceCategory::ProxySource,
            source_kind: kind,
            type_badge: String::new(),
            kind_subtitle: String::new(),
            is_local: kind == ResourceSourceKind::LocalList,
            title: title.into(),
            raw_source: src.into(),
            url_masked: "https://a.example.com/***".into(),
            local_file_path: None,
            sync_state: crate::surge::ResourceSyncState::Ready,
            updated_at_ts: None,
            updated_at_full: String::new(),
            bound_policies: bound.into_iter().map(str::to_string).collect(),
            rule_flags: String::new(),
            rule_order: None,
            item_count: Some(20),
            file_size_bytes: None,
            hit_count: 0,
            nodes: vec![],
            from_module: None,
        }
    }

    #[test]
    fn options_mark_current_and_deduplicate_and_mask_urls() {
        let resources = vec![
            proxy_resource("r1", ResourceSourceKind::LocalList, "小飞象节点", "XFX.list", vec!["小飞象"]),
            proxy_resource("r2", ResourceSourceKind::Include, "主机场", "https://secret.example.com/token", vec![]),
        ];
        let opts = group_source_options(&resources, "小飞象", sample_profile(), true);
        assert_eq!(opts.len(), 3);
        assert!(matches!(opts[0].target, GroupSourceTarget::AllProxies));
        assert!(!opts[0].is_current);
        assert_eq!(opts[1].label, "小飞象节点");
        assert!(opts[1].is_current);
        assert!(!opts[1].detail.contains("关联: 小飞象"));
        assert!(!opts[2].detail.contains("token"));
        assert!(opts[2].detail.contains("https://a.example.com/***"));

        // Switching Ads to XFX.list marks option 1 current via profile text.
        let switched = replaced_group_source(
            sample_profile(),
            "Ads",
            &GroupSourceTarget::PolicyPath("XFX.list".into()),
        )
        .unwrap();
        let ads_opts = group_source_options(&resources, "Ads", &switched, true);
        assert!(!ads_opts[0].is_current);
        assert!(ads_opts[1].is_current);

        // Unknown current policy-path is still listed so user can see current state.
        let custom = sample_profile().replace(
            "小飞象 = select, policy-path=XFX.list",
            "小飞象 = select, policy-path=custom.list",
        );
        let c_opts = group_source_options(&resources, "小飞象", &custom, true);
        assert_eq!(c_opts.len(), 4);
        assert!(c_opts[3].is_current);
    }

    #[test]
    fn mihomo_options_mark_current_provider_and_all_proxies() {
        let yaml = r#"proxy-providers:
  SubA:
    type: http
    url: https://secret.example.com/sub?token=abc
  SubB:
    type: file
    path: ./providers/sub-b.yaml

proxy-groups:
  - name: AI
    type: select
    use:
      - SubA
  - name: Proxy
    type: select
    include-all-proxies: true
"#;
        let opts_ai = mihomo_group_source_options(&[], "AI", yaml, true);
        assert_eq!(opts_ai.len(), 3);
        assert!(matches!(opts_ai[0].target, GroupSourceTarget::AllProxies));
        assert!(!opts_ai[0].is_current);
        assert_eq!(opts_ai[1].label, "SubA");
        assert!(opts_ai[1].is_current);
        assert!(!opts_ai[1].detail.contains("token=abc"));
        assert_eq!(opts_ai[2].label, "SubB");
        assert!(!opts_ai[2].is_current);

        let opts_proxy = mihomo_group_source_options(&[], "Proxy", yaml, true);
        assert!(opts_proxy[0].is_current);
        assert!(!opts_proxy[1].is_current);
        assert!(!opts_proxy[2].is_current);
    }
}
