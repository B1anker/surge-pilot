use super::convert::{
    convert_surge_proxy_list_to_provider_yaml, convert_surge_to_mihomo_yaml,
    map_macos_process_to_windows,
};
use super::yaml;
use crate::surge::backups::{
    atomic_write, create_backup_from_dir, managed_backups_dir, rollback_files,
};
use crate::surge::split_surge_csv;
use serde::Deserialize;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAX_ZIP_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
const MAX_REMOTE_INCLUDE_BYTES: usize = 8 * 1024 * 1024;
const MAX_REMOTE_INCLUDES_PER_RUN: usize = 16;

type FetchRemote<'a> = &'a dyn Fn(&str) -> Result<String, String>;

#[derive(Clone, Debug)]
pub struct MihomoImportPlan {
    pub source_name: String,
    pub kind_label: String,
    pub profile_name: String,
    pub target_path: PathBuf,
    pub config_dir: PathBuf,
    pub yaml_text: String,
    /// (relative path under config_dir, content) for local provider YAML files to write.
    pub provider_files: Vec<(String, String)>,
    pub policy_group_selections: BTreeMap<String, String>,
    /// Other `.conf` profiles bundled in the zip that the user can switch to.
    pub available_profiles: Vec<String>,
    pub source_path: PathBuf,
    pub stats_lines: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct MihomoImportSummary {
    pub safety_backup_name: String,
    pub reloaded: bool,
    pub prechecked: bool,
    pub core_auto_started: bool,
    pub applied_selections: usize,
    pub warnings: Vec<String>,
}

#[derive(Deserialize, Default)]
struct BundleManifest {
    #[serde(default)]
    active_profile: String,
    #[serde(default)]
    redacted: bool,
    #[serde(default)]
    app_version: String,
    #[serde(default)]
    exported_at_local: String,
    #[serde(default)]
    files: Vec<ManifestFileEntry>,
    #[serde(default)]
    policy_group_selections: BTreeMap<String, String>,
    #[serde(default)]
    outbound_mode: String,
}

#[derive(Deserialize, Default)]
struct ManifestFileEntry {
    #[serde(default)]
    file_name: String,
    #[serde(default)]
    category: String,
}

pub fn inspect_mihomo_import(path: &Path) -> Result<MihomoImportPlan, String> {
    let target_path = super::config_file_path();
    let config_dir = super::config_dir();
    let existing_yaml = fs::read_to_string(&target_path).ok();
    let fetch = real_cached_fetcher();
    inspect_mihomo_import_inner(
        path,
        &target_path,
        &config_dir,
        existing_yaml.as_deref(),
        None,
        &fetch,
    )
}

/// Re-inspects an import source with a chosen main `.conf` profile from the bundle.
pub fn inspect_mihomo_import_profile(
    path: &Path,
    profile_key: &str,
) -> Result<MihomoImportPlan, String> {
    let target_path = super::config_file_path();
    let config_dir = super::config_dir();
    let existing_yaml = fs::read_to_string(&target_path).ok();
    let fetch = real_cached_fetcher();
    inspect_mihomo_import_inner(
        path,
        &target_path,
        &config_dir,
        existing_yaml.as_deref(),
        Some(profile_key),
        &fetch,
    )
}

fn offline_fetch(url: &str) -> Result<String, String> {
    Err(format!("离线预览未联网拉取 {}", redact_url_label(url)))
}

fn real_cached_fetcher() -> impl Fn(&str) -> Result<String, String> {
    let cache: RefCell<HashMap<String, Result<String, String>>> = RefCell::new(HashMap::new());
    move |url: &str| -> Result<String, String> {
        if let Some(hit) = cache.borrow().get(url) {
            return hit.clone();
        }
        let res = super::http::fetch_remote_text(
            url,
            Duration::from_secs(25),
            MAX_REMOTE_INCLUDE_BYTES,
        );
        cache.borrow_mut().insert(url.to_string(), res.clone());
        res
    }
}

pub(crate) fn inspect_mihomo_import_for(
    path: &Path,
    target_path: &Path,
    config_dir: &Path,
    existing_yaml: Option<&str>,
) -> Result<MihomoImportPlan, String> {
    inspect_mihomo_import_inner(
        path,
        target_path,
        config_dir,
        existing_yaml,
        None,
        &offline_fetch,
    )
}

fn inspect_mihomo_import_inner(
    path: &Path,
    target_path: &Path,
    config_dir: &Path,
    existing_yaml: Option<&str>,
    selected_profile: Option<&str>,
    fetch_remote: FetchRemote,
) -> Result<MihomoImportPlan, String> {
    let bytes = fs::read(path).map_err(|e| format!("读取文件失败: {e}"))?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let source_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("config")
        .to_string();

    let is_zip = ext == "zip" || (bytes.starts_with(b"PK") && ext != "conf");
    let looks_surge = {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(8192)]);
        head.contains("[General]") || head.contains("[Proxy Group]") || head.contains("[Rule]")
    };

    let mut plan = if is_zip {
        inspect_zip(
            path,
            &source_name,
            target_path,
            config_dir,
            existing_yaml,
            selected_profile,
            fetch_remote,
        )
    } else if ext == "conf" || looks_surge {
        let text = String::from_utf8(bytes).map_err(|_| "Surge 配置不是有效的 UTF-8 文本".to_string())?;
        inspect_surge_conf(
            &text,
            source_name,
            path.parent(),
            "Surge 配置文件（.conf）".to_string(),
            target_path,
            config_dir,
            existing_yaml,
            fetch_remote,
        )
    } else if ext == "yaml" || ext == "yml" || bytes.contains(&b'\n') {
        let text = String::from_utf8(bytes).map_err(|_| "YAML 文件不是有效的 UTF-8 文本".to_string())?;
        inspect_mihomo_yaml(&text, source_name, target_path, config_dir)
    } else {
        Err("不支持的文件格式：请选择 Surge Pilot 导出的 .zip、Surge .conf 或 mihomo .yaml 配置".into())
    }?;
    plan.source_path = path.to_path_buf();
    Ok(plan)
}

fn inspect_zip(
    path: &Path,
    source_name: &str,
    target_path: &Path,
    config_dir: &Path,
    existing_yaml: Option<&str>,
    selected_profile: Option<&str>,
    fetch_remote: FetchRemote,
) -> Result<MihomoImportPlan, String> {
    let file = fs::File::open(path).map_err(|e| format!("打开 zip 失败: {e}"))?;
    let (files, manifest_raw) = read_zip_profiles(file)?;

    let manifest: Option<BundleManifest> = manifest_raw
        .map(|raw| serde_json::from_str(&raw).map_err(|e| format!("manifest.json 解析失败: {e}")))
        .transpose()?;
    if manifest.as_ref().is_some_and(|m| m.redacted) {
        return Err("该配置包是脱敏导出包（私有链接与凭据已打码），不能作为配置导入".into());
    }

    let mut warnings = Vec::new();
    let mut info_line = String::new();
    if let Some(m) = &manifest {
        info_line = format!(
            "配置包版本 v{} · 导出于 {}",
            if m.app_version.is_empty() { "?" } else { &m.app_version },
            if m.exported_at_local.is_empty() { "未知时间" } else { &m.exported_at_local }
        );
    }

    // Locate main profile: explicit selection -> manifest active_profile -> category -> heuristic.
    let mut candidates: Vec<&String> = files
        .keys()
        .filter(|k| !k.contains('/') && k.to_ascii_lowercase().ends_with(".conf"))
        .collect();
    candidates.sort();

    // If the zip contains no Surge `.conf` profiles, support restoring a mihomo YAML export bundle
    // (Windows -> Windows migration with config.yaml + local providers + policy group selections).
    if candidates.is_empty() {
        let mut yaml_candidates: Vec<&String> = files
            .keys()
            .filter(|k| {
                !k.contains('/')
                    && (k.to_ascii_lowercase().ends_with(".yaml")
                        || k.to_ascii_lowercase().ends_with(".yml"))
            })
            .collect();
        yaml_candidates.sort();
        if !yaml_candidates.is_empty() {
            let mut chosen_yaml: Option<String> = None;
            if let Some(want) = selected_profile {
                let want_clean = want.trim();
                if let Some(found) = yaml_candidates.iter().find(|k| k.as_str() == want_clean) {
                    chosen_yaml = Some((*found).clone());
                }
            }
            if chosen_yaml.is_none() {
                if let Some(m) = &manifest {
                    let active = m.active_profile.trim();
                    if !active.is_empty() {
                        chosen_yaml = yaml_candidates
                            .iter()
                            .find(|k| {
                                k.eq_ignore_ascii_case(&format!("{active}.yaml"))
                                    || k.eq_ignore_ascii_case(&format!("{active}.yml"))
                                    || k.strip_suffix(".yaml").is_some_and(|s| s.eq_ignore_ascii_case(active))
                                    || k.strip_suffix(".yml").is_some_and(|s| s.eq_ignore_ascii_case(active))
                            })
                            .map(|s| (*s).clone());
                    }
                }
            }
            if chosen_yaml.is_none() {
                chosen_yaml = yaml_candidates
                    .iter()
                    .find(|k| {
                        k.eq_ignore_ascii_case("config.yaml")
                            || k.eq_ignore_ascii_case("config.yml")
                    })
                    .or_else(|| yaml_candidates.first())
                    .map(|s| (*s).clone());
            }
            let main_key = chosen_yaml.unwrap();
            let main_text = files.get(&main_key).cloned().unwrap_or_default();
            let mut plan = inspect_mihomo_yaml(
                &main_text,
                source_name.to_string(),
                target_path,
                config_dir,
            )?;
            plan.kind_label = "mihomo 导出配置包（.zip）".to_string();
            plan.profile_name = Path::new(&main_key)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("config")
                .to_string();
            plan.available_profiles = yaml_candidates.iter().map(|s| s.to_string()).collect();

            let mut bundled_providers: Vec<(String, String)> = files
                .iter()
                .filter(|(k, _)| k.as_str() != main_key.as_str() && k.contains('/'))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            bundled_providers.sort_by(|a, b| a.0.cmp(&b.0));
            if !bundled_providers.is_empty() {
                plan.stats_lines
                    .push(format!("附带本地 Provider / 规则集文件 {} 个", bundled_providers.len()));
            }
            plan.provider_files = bundled_providers;

            if let Some(m) = &manifest {
                plan.policy_group_selections = m.policy_group_selections.clone();
                let mode = m.outbound_mode.trim();
                if matches!(mode, "rule" | "global" | "direct") {
                    plan.yaml_text =
                        replace_top_level_value(&plan.yaml_text, "mode", &format!("mode: {mode}"));
                }
                plan.stats_lines.push(format!(
                    "策略组选择恢复：{} 项 · 出站模式：{}",
                    m.policy_group_selections.len(),
                    if matches!(mode, "rule" | "global" | "direct") {
                        mode
                    } else {
                        "rule"
                    }
                ));
            }
            if !info_line.is_empty() {
                plan.stats_lines.insert(0, info_line);
            }
            return Ok(plan);
        }
    }

    let mut chosen: Option<String> = None;
    if let Some(want) = selected_profile {
        let want_clean = want.trim();
        if let Some(found) = candidates.iter().find(|k| k.as_str() == want_clean) {
            chosen = Some((*found).clone());
        }
    }
    if chosen.is_none() {
        if let Some(m) = &manifest {
            let active = m.active_profile.trim();
            if !active.is_empty() {
                chosen = candidates
                    .iter()
                    .find(|k| {
                        k.as_str() == format!("{active}.conf")
                            || k.strip_suffix(".conf") == Some(active)
                    })
                    .map(|s| (*s).clone());
            }
            if chosen.is_none() {
                if let Some(entry) = m.files.iter().find(|f| f.category == "surge_main_profile") {
                    chosen = candidates
                        .iter()
                        .find(|k| **k == &entry.file_name)
                        .map(|s| (*s).clone());
                }
            }
        }
    }
    if chosen.is_none() {
        chosen = candidates
            .iter()
            .find(|k| {
                files
                    .get(k.as_str())
                    .is_some_and(|t| t.contains("[Rule]") || t.contains("[Proxy Group]"))
            })
            .map(|s| (*s).clone());
    }
    let main_key = chosen.ok_or_else(|| {
        "压缩包内未找到 Surge 主配置（profiles/*.conf），请确认是 Surge Pilot 导出的完整配置包".to_string()
    })?;
    let main_text = files.get(&main_key).cloned().unwrap_or_default();

    let profile_name = Path::new(&main_key)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("config")
        .to_string();

    let other_profiles: Vec<String> = candidates
        .iter()
        .filter(|k| **k != &main_key)
        .map(|s| (*s).clone())
        .collect();
    if !other_profiles.is_empty() {
        warnings.push(format!(
            "仅导入当前选定的主配置「{profile_name}」，包内其他 {} 个配置文件未导入（{}）；如需使用可在下方切换主配置后重新预览",
            other_profiles.len(),
            other_profiles.join("、")
        ));
    }

    let lookup = |name: &str| -> Option<String> { lookup_bundle_file(&files, name) };
    let mut plan = build_from_surge_text(
        &main_text,
        source_name.to_string(),
        profile_name,
        "Surge 导出配置包（.zip，自动转换为 mihomo YAML）".to_string(),
        &lookup,
        target_path,
        config_dir,
        existing_yaml,
        fetch_remote,
    )?;
    plan.available_profiles = candidates
        .iter()
        .map(|s| s.to_string())
        .collect();
    for w in warnings {
        if !plan.warnings.contains(&w) {
            plan.warnings.push(w);
        }
    }

    let sgmodules: Vec<&String> = files
        .keys()
        .filter(|k| k.to_ascii_lowercase().ends_with(".sgmodule"))
        .filter(|k| {
            files
                .get(k.as_str())
                .is_some_and(|t| t.lines().any(|l| {
                    let t = l.trim();
                    !t.is_empty() && !t.starts_with('#') && !t.starts_with('[')
                }))
        })
        .collect();
    if !sgmodules.is_empty() {
        plan.warnings.push(format!(
            "包内包含 Surge 模块文件（{}），模块机制不适用于 mihomo 内核，未导入；如其中含代理或规则请确认已在主配置覆盖",
            sgmodules
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("、")
        ));
    }

    if let Some(m) = &manifest {
        plan.policy_group_selections = m.policy_group_selections.clone();
        let mode = m.outbound_mode.trim();
        if matches!(mode, "rule" | "global" | "direct") {
            plan.yaml_text = replace_top_level_value(&plan.yaml_text, "mode", &format!("mode: {mode}"));
        }
        plan.stats_lines.push(format!(
            "策略组选择恢复：{} 项 · 出站模式：{}",
            m.policy_group_selections.len(),
            if matches!(mode, "rule" | "global" | "direct") { mode } else { "rule" }
        ));
    }
    if !info_line.is_empty() {
        plan.stats_lines.insert(0, info_line);
    }

    // Flag selections pointing to policy groups that do not exist in converted YAML.
    let known_groups: HashSet<String> = yaml::extract_proxy_groups(&plan.yaml_text)
        .into_iter()
        .map(|g| g.label)
        .collect();
    for group in plan.policy_group_selections.keys() {
        if !known_groups.contains(group) {
            plan.warnings.push(format!(
                "原策略组「{group}」不在转换后的配置中，对应节点选择将无法恢复"
            ));
        }
    }

    Ok(plan)
}

fn inspect_surge_conf(
    text: &str,
    source_name: String,
    base_dir: Option<&Path>,
    kind_label: String,
    target_path: &Path,
    config_dir: &Path,
    existing_yaml: Option<&str>,
    fetch_remote: FetchRemote,
) -> Result<MihomoImportPlan, String> {
    let lookup = |name: &str| -> Option<String> {
        let dir = base_dir?;
        let clean = safe_local_name(name)?;
        fs::read_to_string(dir.join(clean)).ok()
    };
    let profile_name = Path::new(&source_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("config")
        .to_string();
    build_from_surge_text(
        text,
        source_name,
        profile_name,
        kind_label,
        &lookup,
        target_path,
        config_dir,
        existing_yaml,
        fetch_remote,
    )
}

fn inspect_mihomo_yaml(
    text: &str,
    source_name: String,
    target_path: &Path,
    config_dir: &Path,
) -> Result<MihomoImportPlan, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("YAML 配置文件为空".into());
    }
    let looks_yaml = [
        "rules:",
        "proxies:",
        "proxy-groups:",
        "mixed-port:",
        "external-controller:",
        "dns:",
    ]
    .iter()
    .any(|k| trimmed.contains(k));
    if !looks_yaml {
        return Err("文件内容不像 mihomo / Clash 配置 YAML（未找到 rules、proxies、proxy-groups 等字段）".into());
    }
    let groups = yaml::extract_proxy_groups(text);
    let rules_count = count_yaml_list_section(text, "rules");
    Ok(MihomoImportPlan {
        source_name,
        kind_label: "mihomo / Clash YAML 配置".to_string(),
        profile_name: "config".to_string(),
        target_path: target_path.to_path_buf(),
        config_dir: config_dir.to_path_buf(),
        yaml_text: text.to_string(),
        provider_files: Vec::new(),
        policy_group_selections: BTreeMap::new(),
        available_profiles: Vec::new(),
        source_path: PathBuf::new(),
        stats_lines: vec![
            format!("策略组 {} 个 · 规则 {rules_count} 条", groups.len()),
            format!("目标文件：{}", target_path.display()),
        ],
        warnings: Vec::new(),
    })
}

fn build_from_surge_text(
    text: &str,
    source_name: String,
    profile_name: String,
    kind_label: String,
    lookup: &dyn Fn(&str) -> Option<String>,
    target_path: &Path,
    config_dir: &Path,
    existing_yaml: Option<&str>,
    fetch_remote: FetchRemote,
) -> Result<MihomoImportPlan, String> {
    if !text.contains('[') {
        return Err("Surge 配置缺少 [General]/[Rule] 等分节标记，无法识别".into());
    }
    let mut warnings = Vec::new();
    let mut visited = HashSet::new();
    let mut remote_urls = HashSet::new();
    let expanded = expand_includes(
        text,
        lookup,
        fetch_remote,
        &mut visited,
        &mut remote_urls,
        &mut warnings,
        0,
    );

    let mut provider_files: Vec<(String, String)> = Vec::new();
    let mut local_provider_idx = 0usize;
    let mut prepared_lines = Vec::new();
    let mut section = String::new();

    for raw in expanded.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed.to_ascii_lowercase();
            prepared_lines.push(trimmed.to_string());
            continue;
        }
        if section == "[proxy group]" && !trimmed.starts_with('#') {
            if let Some((gname, rhs)) = trimmed.split_once('=') {
                let parts = split_surge_csv(rhs);
                let mut kept = Vec::new();
                let mut rewritten_policy_path: Option<String> = None;
                for item in &parts {
                    let t = item.trim();
                    if let Some((k, v)) = t.split_once('=') {
                        if k.trim().eq_ignore_ascii_case("policy-path") {
                            let pp = v.trim().trim_matches('"');
                            if !pp.starts_with("http://") && !pp.starts_with("https://") {
                                match safe_local_name(pp).and_then(lookup) {
                                    Some(list_text) => {
                                        let file_name = format!("local-policy-{}.yaml", local_provider_idx);
                                        local_provider_idx += 1;
                                        let rel = format!("providers/{file_name}");
                                        let provider_yaml = convert_surge_proxy_list_to_provider_yaml(&list_text);
                                        let count = provider_yaml.matches("  - name:").count();
                                        if count > 0 {
                                            warnings.push(format!(
                                                "本地策略列表 {pp} 已转为 mihomo 文件代理提供者（{count} 个节点），保存在 providers/ 下随配置加载"
                                            ));
                                        } else {
                                            warnings.push(format!(
                                                "本地策略列表 {pp} 未解析出可识别的节点（仅支持 ss/trojan/socks5/http 行格式）"
                                            ));
                                        }
                                        provider_files.push((rel, provider_yaml));
                                        rewritten_policy_path = Some(file_name);
                                        continue;
                                    }
                                    None => {
                                        warnings.push(format!(
                                            "策略组「{}」的本地 policy-path={pp} 在包内/同目录未找到，已移除该项避免 mihomo 加载失败",
                                            gname.trim()
                                        ));
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    kept.push(t.to_string());
                }
                if let Some(abs) = rewritten_policy_path {
                    kept.push(format!("policy-path=\"{abs}\""));
                }
                prepared_lines.push(format!("{} = {}", gname.trim(), kept.join(", ")));
                continue;
            }
        }
        prepared_lines.push(raw.to_string());
    }

    let resolved_surge = prepared_lines.join("\n");
    collect_rule_loss_warnings(&resolved_surge, &mut warnings);

    let mut yaml_text = convert_surge_to_mihomo_yaml(&resolved_surge);
    yaml_text = absolutize_provider_paths(&yaml_text, config_dir);
    if let Some(existing) = existing_yaml {
        yaml_text = preserve_controller(&yaml_text, existing);
    }
    let (updated_yaml, tun_enabled) = apply_tun_policy(&yaml_text, existing_yaml);
    yaml_text = updated_yaml;

    // Warn if rulesets providers or proxy providers reference unreachable hosts offline? (reload handles)
    let rules_count = count_yaml_list_section(&yaml_text, "rules");
    let group_count = yaml::extract_proxy_groups(&yaml_text).len();
    let host_dns_count = yaml::parse_mihomo_hosts(&yaml_text).len();

    let mut stats_lines = vec![
        format!("识别主配置：{profile_name} · 策略组 {group_count} 个 · 规则 {rules_count} 条"),
        format!("Host / 指定 DNS 条目：{host_dns_count} 条"),
        format!("写入目标：{}", target_path.display()),
    ];
    if yaml::extract_controller_info(&yaml_text).0.is_some() {
        stats_lines.push("保留当前 External Controller 地址与密钥，避免重载后失联".to_string());
    }
    if !tun_enabled {
        warnings.push(
            "已默认关闭 TUN 网卡（沿用系统代理端口模式，避免无管理员权限时 TUN 启动失败）；如需全局接管流量，可在生成配置的 tun.enable 中开启并重启内核".to_string(),
        );
    }

    Ok(MihomoImportPlan {
        source_name,
        kind_label,
        profile_name,
        target_path: target_path.to_path_buf(),
        config_dir: config_dir.to_path_buf(),
        yaml_text,
        provider_files,
        policy_group_selections: BTreeMap::new(),
        available_profiles: Vec::new(),
        source_path: PathBuf::new(),
        stats_lines,
        warnings,
    })
}

/// CLI preview helper for `--convert-surge bundle.zip` without an output path.
pub fn inspect_mihomo_import_for_preview(
    src: &Path,
    cfg_target: &Path,
    config_dir: &Path,
) -> Result<(String, Vec<String>), String> {
    let plan = inspect_mihomo_import_for(src, cfg_target, config_dir, None)?;
    Ok((plan.yaml_text, plan.warnings))
}

/// CLI / headless helper: converts a Surge Pilot `.zip` export bundle into a mihomo
/// `config.yaml` plus any local proxy provider YAML files next to `dst`.
pub fn convert_bundle_to_output(src: &Path, dst: &Path) -> Result<(usize, Vec<String>), String> {
    let config_dir = dst.parent().unwrap_or_else(|| Path::new("."));
    let existing = fs::read_to_string(dst).ok();
    let fetch = real_cached_fetcher();
    let plan = inspect_mihomo_import_inner(
        src,
        dst,
        config_dir,
        existing.as_deref(),
        None,
        &fetch,
    )?;
    for (rel, content) in &plan.provider_files {
        let p = config_dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
        }
        fs::write(&p, content).map_err(|e| format!("写入 provider {} 失败: {e}", p.display()))?;
    }
    if let Some(parent) = dst.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("创建输出目录失败: {e}"))?;
        }
    }
    fs::write(dst, &plan.yaml_text).map_err(|e| format!("写入 {} 失败: {e}", dst.display()))?;
    Ok((plan.provider_files.len(), plan.warnings))
}

pub fn apply_mihomo_import(plan: &MihomoImportPlan) -> Result<MihomoImportSummary, String> {
    // Validate with `mihomo -t` BEFORE acquiring `.lock` and BEFORE touching any live file.
    // Precheck spawns child processes and downloads caches, neither of which is allowed under `.lock`.
    let core_bin = super::core::find_core_binary();
    let mut prechecked = false;
    if let Some(core) = &core_bin {
        super::core::precheck_plan(plan, core)?;
        prechecked = true;
    }

    let backups_root = managed_backups_dir();
    let mut summary = {
        let lock_dir = crate::platform::support_dir();
        crate::platform::create_private_dir(&lock_dir, true)
            .map_err(|e| format!("创建运行目录失败: {e}"))?;
        let lock = fs::File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(lock_dir.join(".lock"))
            .map_err(|e| format!("无法打开配置锁文件: {e}"))?;
        lock.try_lock().map_err(|_| "有其他配置正在写入，请稍后再试")?;
        let res = apply_mihomo_import_locked(plan, &backups_root, true);
        drop(lock);
        res?
    };
    summary.prechecked = prechecked;

    // If the External Controller wasn't reachable and Surge Pilot owns a local endpoint,
    // bring up our own standalone mihomo core (still outside `.lock`).
    if !summary.reloaded && core_bin.is_some() {
        let settings = super::load_settings();
        if is_local_controller_url(&settings.api_url) {
            match super::core::start_independent_core(&plan.target_path) {
                Ok(_) if super::is_api_reachable() => {
                    summary.core_auto_started = true;
                    summary.reloaded = true;
                    summary
                        .warnings
                        .retain(|w| !w.contains("mihomo External Controller 当前不可达"));
                    restore_group_selections(plan, &mut summary.applied_selections, &mut summary.warnings);
                }
                Ok(msg) => {
                    summary.warnings.push(format!(
                        "已启动独立 mihomo 进程，但 External Controller（{}）尚未连通：{msg}",
                        settings.api_url
                    ));
                }
                Err(e) => {
                    summary.warnings.push(format!(
                        "独立 mihomo 内核自动启动失败（配置已写入且通过预检）：{e}"
                    ));
                }
            }
        }
    }

    Ok(summary)
}

fn is_local_controller_url(url: &str) -> bool {
    match url::Url::parse(url.trim()) {
        Ok(u) => matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")),
        Err(_) => false,
    }
}

#[cfg(test)]
pub(crate) fn apply_mihomo_import_for_test(
    plan: &MihomoImportPlan,
    backups_root: &Path,
) -> Result<MihomoImportSummary, String> {
    apply_mihomo_import_locked(plan, backups_root, false)
}

fn apply_mihomo_import_locked(
    plan: &MihomoImportPlan,
    backups_root: &Path,
    try_reload: bool,
) -> Result<MihomoImportSummary, String> {
    crate::platform::create_private_dir(&plan.config_dir, true)
        .map_err(|e| format!("创建 mihomo 配置目录失败: {e}"))?;

    // 1. Full snapshot into managed backups so it shows up in the Backup view as well.
    let mut safety_backup_name = String::new();
    if plan.config_dir.is_dir() {
        let entries_before = fs::read_dir(&plan.config_dir)
            .map(|it| it.count())
            .unwrap_or(0);
        if entries_before > 0 {
            let name = create_backup_from_dir(
                &plan.config_dir,
                backups_root,
                "mihomo 导入配置前自动保护",
            )
            .map_err(|e| format!("创建导入前备份失败，未修改任何文件：{e}"))?;
            safety_backup_name = name;
        }
    }

    // 2. Track exact previous bytes for rollback of config + provider files.
    let mut targets: Vec<PathBuf> = vec![plan.target_path.clone()];
    for (rel, _) in &plan.provider_files {
        targets.push(plan.config_dir.join(rel));
    }
    let originals: Vec<(PathBuf, Option<Vec<u8>>)> = targets
        .iter()
        .map(|p| (p.clone(), fs::read(p).ok()))
        .collect();

    // 3. Write provider files then main config atomically.
    let write_res: Result<(), String> = (|| {
        for (rel, content) in &plan.provider_files {
            let dest = plan.config_dir.join(rel);
            if let Some(parent) = dest.parent() {
                crate::platform::create_private_dir(parent, true)
                    .map_err(|e| format!("创建 providers 目录失败: {e}"))?;
            }
            atomic_write(&dest, content.as_bytes())?;
        }
        atomic_write(&plan.target_path, plan.yaml_text.as_bytes())?;
        Ok(())
    })();
    if let Err(e) = write_res {
        rollback_files(&originals);
        return Err(format!("写入配置失败，已恢复原文件：{e}"));
    }

    // 4. Hot reload + restore selections when External Controller is reachable.
    let mut reloaded = false;
    let mut applied_selections = 0usize;
    let mut warnings = plan.warnings.clone();
    if try_reload && super::is_api_reachable() {
        match super::reload_config(&plan.target_path) {
            Ok(()) => reloaded = true,
            Err(msg) => {
                rollback_files(&originals);
                let _ = super::reload_config(&plan.target_path);
                return Err(format!("mihomo 重载失败，已自动回滚到原配置：{msg}"));
            }
        }

        restore_group_selections(plan, &mut applied_selections, &mut warnings);
    } else if try_reload {
        warnings.push(
            "mihomo External Controller 当前不可达：配置已写入磁盘但未热重载，启动 mihomo 后生效".to_string(),
        );
    }

    Ok(MihomoImportSummary {
        safety_backup_name,
        reloaded,
        prechecked: false,
        core_auto_started: false,
        applied_selections,
        warnings,
    })
}

fn restore_group_selections(
    plan: &MihomoImportPlan,
    applied_selections: &mut usize,
    warnings: &mut Vec<String>,
) {
    if plan.policy_group_selections.is_empty() {
        return;
    }
    // HTTP proxy providers download asynchronously after reload; retry briefly so
    // fresh provider nodes have time to appear in the policy groups.
    let mut pending: Vec<(String, String)> = plan
        .policy_group_selections
        .iter()
        .map(|(g, o)| (g.clone(), o.clone()))
        .collect();
    for attempt in 0..4 {
        let mut still_pending = Vec::new();
        for (group, option) in pending {
            match super::select_policy_group_option(&group, &option) {
                Ok(()) => *applied_selections += 1,
                Err(e) => still_pending.push((group, option, e)),
            }
        }
        if still_pending.is_empty() {
            break;
        }
        if attempt < 3 {
            std::thread::sleep(Duration::from_millis(900));
        }
        pending = still_pending
            .into_iter()
            .map(|(g, o, _)| (g, o))
            .collect();
        if attempt == 3 {
            for (group, option) in pending.drain(..) {
                warnings.push(format!(
                    "策略组「{group}」未能恢复到原选择「{option}」（可能节点名已变化或订阅尚未拉取完成）"
                ));
            }
        }
    }
}

// --- Pure helpers ---

fn is_zip_entry_safe(name: &str) -> bool {
    !name.contains('\\')
        && !name.starts_with('/')
        && !name.contains(':')
        && !Path::new(name)
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
}

fn safe_local_name(name: &str) -> Option<&str> {
    let clean = name.trim().trim_matches('"');
    if clean.is_empty() || clean.contains("..") || clean.contains('/') || clean.contains('\\') {
        return None;
    }
    Some(clean)
}

fn read_zip_profiles<R: Read + Seek>(
    reader: R,
) -> Result<(HashMap<String, String>, Option<String>), String> {
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|e| format!("zip 格式无效: {e}"))?;
    let mut files = HashMap::new();
    let mut manifest_raw = None;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取 zip 条目失败: {e}"))?;
        let name = crate::surge::export::decode_zip_entry_name(entry.name_raw(), entry.name());
        if name.contains('\0') {
            continue;
        }
        if entry.is_dir() || entry.size() > MAX_ZIP_ENTRY_BYTES {
            continue;
        }
        if !is_zip_entry_safe(&name) {
            continue;
        }
        let mut content = String::new();
        if entry.read_to_string(&mut content).is_err() {
            continue;
        }
        if name == "manifest.json" {
            manifest_raw = Some(content);
            continue;
        }
        let base = if let Some(rest) = name.strip_prefix("profiles/") {
            let parts: Vec<&str> = rest.split('/').collect();
            match parts.as_slice() {
                [_single] => rest,
                [dir, _file]
                    if matches!(
                        dir.to_ascii_lowercase().as_str(),
                        "providers" | "ruleset" | "rules"
                    ) =>
                {
                    rest
                }
                _ => continue,
            }
        } else if name.contains('/') {
            continue;
        } else {
            &name
        };
        let ext_ok = Path::new(base)
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "conf" | "dconf" | "list" | "txt" | "sgmodule" | "yaml" | "yml"
                )
            });
        if ext_ok {
            files.insert(base.to_string(), content);
        }
    }
    Ok((files, manifest_raw))
}

fn lookup_bundle_file(files: &HashMap<String, String>, name: &str) -> Option<String> {
    let clean = safe_local_name(name)?;
    if let Some(v) = files.get(clean) {
        return Some(v.clone());
    }
    let lower = clean.to_ascii_lowercase();
    files
        .iter()
        .find(|(k, _)| k.to_ascii_lowercase() == lower)
        .map(|(_, v)| v.clone())
}

fn expand_includes(
    text: &str,
    lookup: &dyn Fn(&str) -> Option<String>,
    fetch_remote: FetchRemote,
    visited: &mut HashSet<String>,
    remote_urls: &mut HashSet<String>,
    warnings: &mut Vec<String>,
    depth: usize,
) -> String {
    if depth > 8 {
        warnings.push("#!include 嵌套超过 8 层，已截断".into());
        return String::new();
    }
    let mut out = Vec::new();
    let mut section = String::new();
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed.to_ascii_lowercase();
            out.push(trimmed.to_string());
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("#!include") {
            let target = rest.trim().trim_matches('"');
            if target.starts_with("http://") || target.starts_with("https://") {
                match section.as_str() {
                    // Inline-expand remote [Proxy] includes into top-level proxies just like
                    // Surge: Surge groups commonly reference specific node names from the
                    // subscription by name, which only resolve when they are explicit proxies.
                    "[proxy]" | "[proxy group]" | "[rule]" | "[host]" => {
                        let label = redact_url_label(target);
                        if !remote_urls.contains(target) && remote_urls.len() >= MAX_REMOTE_INCLUDES_PER_RUN {
                            warnings.push(format!(
                                "远程 #!include 数量超过 {MAX_REMOTE_INCLUDES_PER_RUN} 个上限，已跳过额外引用（{label}）"
                            ));
                            continue;
                        }
                        let first_fetch = remote_urls.insert(target.to_string());
                        match fetch_remote(target) {
                            Ok(body) => {
                                let body_lines = extract_remote_section_lines(&body, &section);
                                if body_lines.is_empty() {
                                    warnings.push(format!(
                                        "远程 #!include（{label}）下载成功但未解析出对应分节（{section}）的有效行，已跳过"
                                    ));
                                    continue;
                                }
                                let count = body_lines
                                    .iter()
                                    .filter(|l| {
                                        let t = l.trim();
                                        !t.is_empty() && !t.starts_with('#')
                                    })
                                    .count();
                                let synthetic = format!(
                                    "{}\n{}\n",
                                    canonical_section_title(&section),
                                    body_lines.join("\n")
                                );
                                let nested = expand_includes(
                                    &synthetic,
                                    lookup,
                                    fetch_remote,
                                    visited,
                                    remote_urls,
                                    warnings,
                                    depth + 1,
                                );
                                for line in nested.lines() {
                                    let t = line.trim();
                                    if t.starts_with('[') && t.ends_with(']') {
                                        continue;
                                    }
                                    out.push(line.to_string());
                                }
                                if first_fetch || count > 0 {
                                    warnings.push(format!(
                                        "已联网拉取并内联展开远程 #!include（{label} → {section}，{count} 行）；后续内核侧不再自动更新该部分，规则更新需重新导入"
                                    ));
                                }
                                // Re-anchor section so parent lines following the include stay in place.
                                if !section.is_empty() {
                                    out.push(canonical_section_title(&section));
                                }
                            }
                            Err(e) => {
                                let hint = if e.contains("HTTP 401") || e.contains("HTTP 403") {
                                    "（链接中的 token 被订阅站拒绝或已过期，请到机场后台重新复制最新链接）"
                                } else {
                                    ""
                                };
                                warnings.push(format!(
                                    "远程 #!include（{label}）无法展开：{e}{hint}；对应 {} 部分已跳过",
                                    canonical_section_title(&section)
                                ));
                            }
                        }
                    }
                    _ => {
                        warnings.push(format!(
                            "分节 {section} 中的远程 #!include（{}）不被支持，已跳过",
                            redact_url_label(target)
                        ));
                    }
                }
                continue;
            }
            match safe_local_name(target) {
                Some(clean) if visited.insert(clean.to_string()) => {
                    if let Some(sub) = lookup(clean) {
                        let expanded = expand_includes(
                            &sub,
                            lookup,
                            fetch_remote,
                            visited,
                            remote_urls,
                            warnings,
                            depth + 1,
                        );
                        out.push(expanded);
                        // Re-anchor section so following lines in the parent stay in the right section.
                        if !section.is_empty() {
                            out.push(canonical_section_title(&section));
                        }
                    } else {
                        warnings.push(format!("本地引用 #!include {clean} 在包内/同目录未找到，已跳过"));
                    }
                    visited.remove(clean);
                }
                _ => {
                    warnings.push(format!("忽略不安全的本地引用：{target}"));
                }
            }
            continue;
        }
        out.push(raw.to_string());
    }
    out.join("\n")
}

fn canonical_section_title(section_lower: &str) -> String {
    match section_lower {
        "[proxy group]" => "[Proxy Group]".into(),
        "[rule]" => "[Rule]".into(),
        "[host]" => "[Host]".into(),
        "[proxy]" => "[Proxy]".into(),
        other => other.to_string(),
    }
}

fn section_key_normalized(raw_header: &str) -> String {
    raw_header
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Extracts lines belonging to `section_lower` (`[proxy]`, `[proxy group]`, `[rule]`, `[host]`) from
/// either a full Surge `.conf` download (with `[Section]` headers) or a bare rule/group/host list.
fn extract_remote_section_lines(body: &str, section_lower: &str) -> Vec<String> {
    let want_key = section_key_normalized(section_lower);
    let has_headers = body.lines().any(|l| {
        let t = l.trim();
        t.starts_with('[') && t.ends_with(']')
    });
    let mut out = Vec::new();
    let mut in_target = !has_headers;

    for raw in body.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_target = section_key_normalized(trimmed) == want_key;
            continue;
        }
        if !in_target || trimmed.is_empty() {
            continue;
        }
        if section_lower == "[host]" {
            if trimmed.starts_with('#') {
                continue;
            }
            if let Some((lhs, rhs)) = trimmed.split_once('=') {
                let domain = lhs.trim();
                if !rhs.trim().is_empty()
                    && (domain.contains('.') || domain.starts_with('*') || domain == "localhost")
                    && !domain.contains(char::is_whitespace)
                {
                    out.push(trimmed.to_string());
                }
            }
        } else if section_lower == "[proxy group]" || section_lower == "[proxy]" {
            if trimmed.starts_with('#') || !trimmed.contains('=') {
                continue;
            }
            out.push(trimmed.to_string());
        } else {
            // [rule]
            if trimmed.starts_with('#') {
                continue;
            }
            out.push(trimmed.to_string());
        }
    }
    out
}

fn redact_url_label(raw: &str) -> String {
    match url::Url::parse(raw.trim()) {
        Ok(u) => {
            let host = u.host_str().unwrap_or("?");
            let path: String = u.path().chars().take(48).collect();
            format!("{host}{path}")
        }
        Err(_) => {
            let clean: String = raw.split('?').next().unwrap_or("").chars().take(48).collect();
            clean
        }
    }
}

fn collect_rule_loss_warnings(resolved_surge: &str, warnings: &mut Vec<String>) {
    let mut section = String::new();
    let mut dropped_proc = 0usize;
    let mut unsupported: BTreeMap<String, usize> = BTreeMap::new();
    let mut unsupported_sections: BTreeMap<String, usize> = BTreeMap::new();

    for raw in resolved_surge.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed.to_ascii_lowercase();
            continue;
        }
        if matches!(
            section.as_str(),
            "[script]" | "[mitm]" | "[module]" | "[url rewrite]" | "[header rewrite]" | "[body rewrite]" | "[mock]"
        ) {
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                *unsupported_sections.entry(section.clone()).or_insert(0) += 1;
            }
            continue;
        }
        if section != "[rule]" || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let body = trimmed.split_once(" # ").map(|(b, _)| b).unwrap_or(trimmed);
        let parts = split_surge_csv(body);
        if parts.is_empty() {
            continue;
        }
        let kw = parts[0].trim().to_ascii_uppercase();
        match kw.as_str() {
            "RULE-SET" if parts.len() >= 3 => {
                let t = parts[1].trim();
                if !t.eq_ignore_ascii_case("LAN") && !t.starts_with("http://") && !t.starts_with("https://") {
                    *unsupported.entry("RULE-SET(本地文件)".to_string()).or_insert(0) += 1;
                }
            }
            "PROCESS-NAME" if parts.len() >= 3 => {
                if map_macos_process_to_windows(parts[1].trim()).is_none() {
                    dropped_proc += 1;
                }
            }
            "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DEST-PORT" | "DST-PORT" | "IN-PORT"
            | "GEOIP" | "FINAL" | "MATCH" => {}
            "AND" if kw.contains("AND") && body.to_ascii_uppercase().contains("PROTOCOL,DOH") => {}
            _ => {
                *unsupported.entry(kw).or_insert(0) += 1;
            }
        }
    }

    if dropped_proc > 0 {
        warnings.push(format!(
            "已跳过 {dropped_proc} 条 macOS 专属路径的 PROCESS-NAME 规则（如 /Users/... 路径，Windows 下无对应路径）；可识别的应用（WeChat/claude 等）已自动映射为 .exe"
        ));
    }
    if !unsupported.is_empty() {
        let detail = unsupported
            .iter()
            .map(|(k, n)| format!("{k} {n} 条"))
            .collect::<Vec<_>>()
            .join("、");
        warnings.push(format!("以下规则类型暂未转换到 mihomo，已跳过：{detail}"));
    }
    if !unsupported_sections.is_empty() {
        let detail = unsupported_sections
            .iter()
            .map(|(k, n)| format!("{k}（{n} 行）"))
            .collect::<Vec<_>>()
            .join("、");
        warnings.push(format!(
            "Surge 专属段落 {detail} 不被 mihomo 支持，已忽略（mihomo 不支持脚本/重写/MITM 规则）"
        ));
    }
}

fn posix_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn yaml_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn absolutize_provider_paths(yaml_text: &str, config_dir: &Path) -> String {
    yaml_text
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            if trimmed.starts_with("path: ./providers/") || trimmed.starts_with("path: ./rulesets/") {
                let val = trimmed.trim_start_matches("path: ").trim();
                let rel = val.trim_matches('\'').trim_matches('"');
                let rel_clean = rel.trim_start_matches("./");
                let abs = posix_path(&config_dir.join(rel_clean));
                let indent = &line[..line.len() - trimmed.len()];
                return format!("{indent}path: {}", yaml_single_quote(&abs));
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

fn replace_top_level_value(yaml_text: &str, key: &str, new_line: &str) -> String {
    let prefix = format!("{key}:");
    yaml_text
        .lines()
        .map(|line| {
            if line.starts_with(&prefix) {
                new_line.to_string()
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

fn preserve_controller(generated: &str, existing: &str) -> String {
    let mut ext_ctrl = None;
    let mut secret = None;
    for line in existing.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        if line.starts_with("external-controller:") {
            ext_ctrl = Some(line.to_string());
        } else if line.starts_with("secret:") {
            secret = Some(line.to_string());
        }
    }
    let mut out = generated.to_string();
    // Only preserve a non-empty controller address (FlClash often writes `external-controller: ""`).
    if let (Some(line), Some(_)) = (ext_ctrl, yaml::extract_controller_info(existing).0) {
        let normalized = line
            .trim_start_matches("external-controller:")
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_string();
        if !normalized.is_empty() {
            out = replace_top_level_value(
                &out,
                "external-controller",
                &format!("external-controller: {normalized}"),
            );
        }
    }
    if let Some(line) = secret {
        if !line.trim_start_matches("secret:").trim().trim_matches('"').trim_matches('\'').is_empty() {
            out = replace_top_level_value(&out, "secret", &line);
        }
    }
    out
}

/// Keeps TUN enabled when the current mihomo config already enables it; otherwise
/// turns TUN off for imported Surge profiles (system-proxy oriented) to avoid
/// failing hot reload without admin/service privileges.
fn apply_tun_policy(generated: &str, existing: Option<&str>) -> (String, bool) {
    let mut desired = false;
    if let Some(ex) = existing {
        let mut in_tun = false;
        for line in ex.lines() {
            if line.starts_with("tun:") {
                in_tun = true;
                continue;
            }
            if in_tun {
                if !line.starts_with(' ') && !line.starts_with('\t') {
                    in_tun = false;
                } else {
                    let t = line.trim();
                    if let Some(v) = t.strip_prefix("enable:") {
                        desired = v.trim().eq_ignore_ascii_case("true");
                    }
                }
            }
        }
    }
    let mut in_tun = false;
    let mut out = Vec::new();
    for line in generated.lines() {
        if line.starts_with("tun:") {
            in_tun = true;
            out.push(line.to_string());
            continue;
        }
        if in_tun {
            if !line.starts_with(' ') && !line.starts_with('\t') {
                in_tun = false;
            } else if line.trim().starts_with("enable:") {
                out.push(format!("  enable: {desired}"));
                continue;
            }
        }
        out.push(line.to_string());
    }
    (out.join("\n") + "\n", desired)
}

fn count_yaml_list_section(text: &str, section_key: &str) -> usize {
    let prefix = format!("{section_key}:");
    let mut inside = false;
    let mut count = 0usize;
    for line in text.lines() {
        if !line.starts_with(' ') && !line.starts_with('\t') {
            if inside {
                break;
            }
            if line.starts_with(&prefix) {
                inside = true;
            }
            continue;
        }
        if inside && line.trim_start().starts_with("- ") {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct TestZip {
        _dir: tempfile::TempDir,
        path: PathBuf,
    }

    fn build_zip(entries: &[(&str, &str)]) -> TestZip {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bundle.zip");
        let file = fs::File::create(&path).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, content) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(content.as_bytes()).unwrap();
        }
        zw.finish().unwrap();
        TestZip { _dir: dir, path }
    }

    const SAMPLE_MAIN: &str = r#"[General]
http-listen = 0.0.0.0:6152
socks5-listen = 0.0.0.0:6153
encrypted-dns-server = https://1.1.1.1/dns-query
dns-server = 223.5.5.5

[Proxy]
DNS Relay US = ss, 183.134.24.58, 13301, encrypt-method=aes-128-gcm, password=pw, udp-relay=true
#!include https://sub.example.com/api?token=abc&target=surge

[Proxy Group]
Proxy = select, include-all-proxies=true
Claude = select, Proxy, include-all-proxies=true
小飞象 = select, policy-path=XFX.list

[Rule]
#!include SurgePilot.dconf
FINAL,Proxy

[Host]
#!include SurgePilot-Host.dconf
"#;

    #[test]
    fn bundle_zip_inlines_includes_converts_policy_list_and_applies_manifest() {
        let manifest = serde_json::json!({
            "format_version": 1,
            "active_profile": "AI - DNS Proxy",
            "redacted": false,
            "app_version": "0.3.2",
            "outbound_mode": "global",
            "policy_group_selections": {
                "Claude": "US 01",
                "小飞象": "XFX01"
            },
            "files": [
                {"file_name": "AI - DNS Proxy.conf", "category": "surge_main_profile"},
                {"file_name": "TAG.conf", "category": "surge_subscription_or_list"}
            ]
        })
        .to_string();
        let zip = build_zip(&[
            ("manifest.json", &manifest),
            ("profiles/AI - DNS Proxy.conf", SAMPLE_MAIN),
            ("profiles/TAG.conf", "[Rule]\nFINAL,DIRECT\n"),
            (
                "profiles/SurgePilot.dconf",
                "[Rule]\nDOMAIN-SUFFIX,youtube.com,小飞象\nRULE-SET,https://example.com/Clash/Google.list,Claude\nPROCESS-NAME,/Users/me/customtool,Claude\nIP-CIDR,10.1.0.0/16,DIRECT\n",
            ),
            ("profiles/SurgePilot-Host.dconf", "[Host]\n*.ts.net = server:100.100.100.100\n"),
            ("profiles/XFX.list", "XFX01 = ss,1.2.3.4,8388,encrypt-method=aes-256-gcm,password=xyz,udp-relay=true\n"),
            ("../evil.conf", "malicious"),
        ]);

        let work = tempfile::tempdir().unwrap();
        let cfg_dir = work.path().join("mihomo");
        let target = cfg_dir.join("config.yaml");
        let existing = "external-controller: 127.0.0.1:19090\nsecret: 'keepme'\n";
        let plan = inspect_mihomo_import_for(&zip.path, &target, &cfg_dir, Some(existing)).unwrap();

        assert_eq!(plan.profile_name, "AI - DNS Proxy");
        assert!(plan.yaml_text.contains("DOMAIN-SUFFIX,youtube.com,小飞象"));
        assert!(plan.yaml_text.contains("'*.ts.net': 100.100.100.100"));
        assert!(plan.yaml_text.contains("mode: global"));
        assert!(plan.yaml_text.contains("external-controller: 127.0.0.1:19090"));
        assert!(plan.yaml_text.contains("secret: 'keepme'"));
        assert!(!plan.yaml_text.contains("./providers/"));
        assert!(!plan.yaml_text.contains("./rulesets/"));
        assert!(plan.yaml_text.contains(&posix_path(&cfg_dir.join("rulesets"))));

        // Policy provider file written
        assert_eq!(plan.provider_files.len(), 1);
        let (rel, content) = &plan.provider_files[0];
        assert!(content.contains("proxies:"));
        assert!(content.contains("name: XFX01") || content.contains("name: 'XFX01'"));
        assert!(content.contains("cipher: aes-256-gcm"));
        assert!(plan.yaml_text.contains(&posix_path(&cfg_dir.join(rel))));

        // Warnings cover skipped Mac-only rules and other profiles
        assert!(plan.warnings.iter().any(|w| w.contains("macOS") || w.contains("IP-CIDR")));
        assert!(plan.warnings.iter().any(|w| w.contains("TAG.conf")));

        // Apply offline into temp dir: writes config + provider + backup snapshot
        let backups_root = work.path().join("backups");
        fs::create_dir_all(&cfg_dir).unwrap();
        fs::write(&target, "mode: rule\nexternal-controller: 127.0.0.1:9090\n").unwrap();
        let summary = apply_mihomo_import_for_test(&plan, &backups_root).unwrap();
        assert!(!summary.reloaded);
        assert_eq!(summary.applied_selections, 0);
        assert!(target.is_file());
        assert!(cfg_dir.join(rel).is_file());
        assert!(backups_root.join(&summary.safety_backup_name).is_dir());
    }

    #[test]
    fn redacted_bundle_is_rejected() {
        let manifest = r#"{"active_profile":"Main","redacted":true}"#;
        let zip = build_zip(&[
            ("manifest.json", manifest),
            ("profiles/Main.conf", SAMPLE_MAIN),
        ]);
        let work = tempfile::tempdir().unwrap();
        let target = work.path().join("config.yaml");
        let err = inspect_mihomo_import_for(&zip.path, &target, work.path(), None).unwrap_err();
        assert!(err.contains("脱敏"));
    }

    #[test]
    fn missing_local_policy_path_is_dropped_without_breaking_group() {
        let zip = build_zip(&[("profiles/Main.conf", SAMPLE_MAIN)]);
        let work = tempfile::tempdir().unwrap();
        let target = work.path().join("config.yaml");
        let plan = inspect_mihomo_import_for(&zip.path, &target, work.path(), None).unwrap();
        assert!(plan.provider_files.is_empty());
        assert!(plan.yaml_text.contains("name: 小飞象"));
        assert!(!plan.yaml_text.contains("type: file\n    path: './providers/XFX"));
        assert!(plan.warnings.iter().any(|w| w.contains("policy-path")));
    }

    #[test]
    fn direct_mihomo_yaml_is_validated_and_preserved() {
        let work = tempfile::tempdir().unwrap();
        let src = work.path().join("mihomo.yaml");
        fs::write(&src, "mixed-port: 7890\nrules:\n  - MATCH,DIRECT\n").unwrap();
        let target = work.path().join("out.yaml");
        let plan = inspect_mihomo_import_for(&src, &target, work.path(), None).unwrap();
        assert_eq!(plan.yaml_text, "mixed-port: 7890\nrules:\n  - MATCH,DIRECT\n");
        assert!(plan.available_profiles.is_empty());
    }

    #[test]
    fn process_mapping_covers_cursor_agent_grok_bot_and_cmux() {
        assert_eq!(
            map_macos_process_to_windows("/Users/seavey/.local/share/cursor-agent/versions/2026/cursor-agent"),
            Some("cursor-agent.exe".to_string())
        );
        assert_eq!(
            map_macos_process_to_windows("\"/Applications/Grok Bot/\""),
            Some("Grok Bot.exe".to_string())
        );
        assert_eq!(
            map_macos_process_to_windows("/Applications/cmux.app/Contents/MacOS/cmux"),
            Some("cmux.exe".to_string())
        );
    }

    #[test]
    fn remote_includes_expand_into_matching_sections_without_leaking_tokens() {
        let main_conf = r#"[General]
http-listen = 0.0.0.0:6152

[Proxy]
#!include https://airport.example.com/sub?token=supersecret&target=surge

[Proxy Group]
Main = select, include-all-proxies=true
#!include https://airport.example.com/sub?token=supersecret&target=surge

[Rule]
#!include https://airport.example.com/sub?token=supersecret&target=surge
#!include https://rules.example.com/list.txt
DOMAIN-SUFFIX,example.org,DIRECT
IN-PORT,6153,"Main"

[Host]
#!include https://airport.example.com/sub?token=supersecret&target=surge
foo.local = 10.0.0.1
"#;
        let zip = build_zip(&[
            ("profiles/AI - DNS Proxy.conf", main_conf),
            ("profiles/TAG.conf", "[Rule]\nDOMAIN-SUFFIX,tag-only.example,MAIN\nFINAL,DIRECT\n"),
        ]);
        let work = tempfile::tempdir().unwrap();
        let target = work.path().join("config.yaml");
        let cfg_dir = work.path();

        let fetch = |url: &str| -> Result<String, String> {
            if url.starts_with("https://rules.example.com/") {
                return Ok("DOMAIN-SUFFIX,from-bare-list.example,Main\n# comment\n".to_string());
            }
            Ok("[Proxy]\nhk1 = ss, 1.2.3.4, 8388, encrypt-method=aes-256-gcm, password=nodepw, udp-relay=true\n\n[Proxy Group]\nFromRemote = select, hk1\n\n[Rule]\nDOMAIN-SUFFIX,from-conf.example,FromRemote\n\n[Host]\n*.corp.example = server:10.1.1.1\ninvalid_general = value\n".to_string())
        };

        let plan = inspect_mihomo_import_inner(
            &zip.path,
            &target,
            cfg_dir,
            None,
            None,
            &fetch,
        )
        .unwrap();

        // Remote [Proxy] include is inlined into top-level proxies (Surge semantics)
        assert!(plan.yaml_text.contains("proxies:"), "yaml was:\n{}", plan.yaml_text);
        assert!(plan.yaml_text.contains("hk1"), "yaml was:\n{}", plan.yaml_text);
        assert!(plan.yaml_text.contains("password: 'nodepw'") || plan.yaml_text.contains("password: nodepw"));
        assert!(!plan.yaml_text.contains("airport.example.com"), "inlined URL must not linger as provider: {}", plan.yaml_text);
        // Main group include-all-proxies picks up inlined manual proxy names explicitly
        assert!(plan.yaml_text.contains("- Main\n") || plan.yaml_text.contains("name: 'Main'") || plan.yaml_text.contains("name: Main"));
        assert!(plan.yaml_text.contains("- hk1"), "include-all-proxies should list inlined node: {}", plan.yaml_text);
        // [Proxy Group] and [Rule] and [Host] remote content inlined
        assert!(plan.yaml_text.contains("FromRemote"), "yaml was:\n{}", plan.yaml_text);
        assert!(plan.yaml_text.contains("from-conf.example"));
        assert!(plan.yaml_text.contains("from-bare-list.example"));
        assert!(plan.yaml_text.contains("example.org"));
        assert!(plan.yaml_text.contains("IN-PORT,6153,Main"), "quoted rule policy should be unquoted: {}", plan.yaml_text);
        assert!(plan.yaml_text.contains("corp.example"));
        assert!(!plan.yaml_text.contains("invalid_general"));
        // No token leaked into warnings
        for w in &plan.warnings {
            assert!(!w.contains("supersecret"), "token leaked in warning: {w}");
        }
        assert_eq!(plan.available_profiles.len(), 2);
        assert_eq!(plan.source_path, zip.path);

        // Switch main profile via profile_key
        let plan2 = inspect_mihomo_import_inner(
            &zip.path,
            &target,
            cfg_dir,
            None,
            Some("TAG.conf"),
            &fetch,
        )
        .unwrap();
        assert_eq!(plan2.profile_name, "TAG");
        assert!(plan2.yaml_text.contains("tag-only.example"));

        // Offline fetch leaves clean warning and keeps rest of config
        let offline_plan = inspect_mihomo_import_for(&zip.path, &target, cfg_dir, None).unwrap();
        assert!(offline_plan.yaml_text.contains("example.org"));
        assert!(offline_plan.warnings.iter().any(|w| w.contains("无法展开")));
        for w in &offline_plan.warnings {
            assert!(!w.contains("supersecret"));
        }
    }
}

