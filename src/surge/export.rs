use super::backups::{
    atomic_write, create_backup_from_dir, managed_backups_dir, rollback_files, surge_profiles_dir,
};
use super::draft::mask_config;
use super::resources::{format_unix_local, now_unix_secs};
use super::{
    PolicyGroup, SURGE_CLI_PATH, get_live_active_profile_name, get_live_policy_groups,
    has_surge_cli,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zip::write::SimpleFileOptions;

const SURGEPILOT_RULES_FILE: &str = "SurgePilot.dconf";
const SURGEPILOT_HOST_FILE: &str = "SurgePilot-Host.dconf";
const SURGEPILOT_MODULE_FILE: &str = "SurgePilot.sgmodule";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFileCategory {
    SurgePilotRules,
    SurgePilotHost,
    SurgePilotModule,
    SurgeMainProfile,
    SurgeSubscriptionOrList,
    OtherProfileFile,
}

impl ExportFileCategory {
    pub fn is_surgepilot(self) -> bool {
        matches!(
            self,
            Self::SurgePilotRules | Self::SurgePilotHost | Self::SurgePilotModule
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SurgePilotRules => "SurgePilot 规则",
            Self::SurgePilotHost => "SurgePilot Host",
            Self::SurgePilotModule => "SurgePilot 模块",
            Self::SurgeMainProfile => "Surge 主配置",
            Self::SurgeSubscriptionOrList => "订阅 / 列表",
            Self::OtherProfileFile => "其他配置",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::SurgePilotRules => "SurgePilot 管理的独立规则文件",
            Self::SurgePilotHost => "SurgePilot 管理的独立 DNS 与 Host 文件",
            Self::SurgePilotModule => "SurgePilot 本地覆写模块",
            Self::SurgeMainProfile => "当前激活的 Surge 主配置（含策略组与引用）",
            Self::SurgeSubscriptionOrList => "Surge 配置文件或本地规则/节点列表",
            Self::OtherProfileFile => "其他本地配置或模块文件",
        }
    }

    fn sort_order(self) -> u8 {
        match self {
            Self::SurgePilotRules => 0,
            Self::SurgePilotHost => 1,
            Self::SurgePilotModule => 2,
            Self::SurgeMainProfile => 3,
            Self::SurgeSubscriptionOrList => 4,
            Self::OtherProfileFile => 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportPlanItem {
    pub file_name: String,
    pub source_path: PathBuf,
    pub category: ExportFileCategory,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportPlan {
    pub active_profile_name: String,
    pub items: Vec<ExportPlanItem>,
    pub subscription_count: usize,
}

impl ExportPlan {
    pub fn filtered(&self, opts: &ExportOptions) -> Vec<&ExportPlanItem> {
        self.items
            .iter()
            .filter(|item| {
                if item.category.is_surgepilot() {
                    opts.include_surgepilot
                } else {
                    opts.include_surge_profiles
                }
            })
            .collect()
    }

    pub fn selected_bytes(&self, opts: &ExportOptions) -> u64 {
        self.filtered(opts).iter().map(|i| i.size_bytes).sum()
    }

    pub fn has_surgepilot(&self) -> bool {
        self.items.iter().any(|i| i.category.is_surgepilot())
    }

    pub fn has_surge_profiles(&self) -> bool {
        self.items.iter().any(|i| !i.category.is_surgepilot())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportOptions {
    pub include_surgepilot: bool,
    pub include_surge_profiles: bool,
    pub redact_secrets: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            include_surgepilot: true,
            include_surge_profiles: true,
            redact_secrets: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportSummary {
    pub output_path: PathBuf,
    pub file_count: usize,
    pub total_size_bytes: u64,
    pub redacted: bool,
}

#[derive(Serialize)]
struct ExportManifest {
    format_version: u32,
    app_version: &'static str,
    exported_at_ts: u64,
    exported_at_local: String,
    active_profile: String,
    redacted: bool,
    include_surgepilot: bool,
    include_surge_profiles: bool,
    files: Vec<ManifestFile>,
    subscriptions: Vec<ManifestSubscription>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    policy_group_selections: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    outbound_mode: Option<String>,
}

#[derive(Serialize)]
struct ManifestFile {
    path: String,
    file_name: String,
    category: ExportFileCategory,
    description: &'static str,
    size_bytes: u64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
struct ManifestSubscription {
    source_file: String,
    kind: &'static str,
    value: String,
}

fn is_mihomo_exportable_filename(name: &str) -> bool {
    if name.starts_with('.') || name.ends_with(".bak") {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".yaml")
        || lower.ends_with(".yml")
        || lower.ends_with(".list")
        || lower.ends_with(".txt")
}

fn is_exportable_filename(name: &str) -> bool {
    if name.starts_with('.') || name.ends_with(".bak") {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".dconf")
        || lower.ends_with(".sgmodule")
        || lower.ends_with(".conf")
        || lower.ends_with(".list")
}

fn classify_file(name: &str, active_profile_name: &str) -> ExportFileCategory {
    if name == SURGEPILOT_RULES_FILE {
        return ExportFileCategory::SurgePilotRules;
    }
    if name == SURGEPILOT_HOST_FILE {
        return ExportFileCategory::SurgePilotHost;
    }
    if name == SURGEPILOT_MODULE_FILE {
        return ExportFileCategory::SurgePilotModule;
    }
    let active_conf = if active_profile_name.ends_with(".conf") {
        active_profile_name.to_string()
    } else {
        format!("{active_profile_name}.conf")
    };
    if !active_profile_name.trim().is_empty() && name == active_conf {
        return ExportFileCategory::SurgeMainProfile;
    }
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".conf") || lower.ends_with(".list") {
        ExportFileCategory::SurgeSubscriptionOrList
    } else {
        ExportFileCategory::OtherProfileFile
    }
}

fn extract_subscriptions(source_file: &str, content: &str) -> Vec<ManifestSubscription> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut section = String::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') && !line.starts_with("#!include") {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line.to_ascii_lowercase();
            continue;
        }
        if let Some(rest) = line.strip_prefix("#!include") {
            let target = rest.trim();
            if target.starts_with("http://") || target.starts_with("https://") {
                let kind = if section == "[host]" {
                    "host_include"
                } else if section == "[proxy]" {
                    "proxy_subscription"
                } else {
                    "include_url"
                };
                let key = (kind, target.to_string());
                if seen.insert(key) {
                    out.push(ManifestSubscription {
                        source_file: source_file.to_string(),
                        kind,
                        value: target.to_string(),
                    });
                }
            }
            continue;
        }
        if section == "[proxy group]" {
            for part in line.split(',') {
                let trimmed = part.trim();
                for prefix in ["policy-path=", "external-policy-url="] {
                    if let Some(val) = trimmed.strip_prefix(prefix) {
                        let v = val.trim();
                        if !v.is_empty() && seen.insert(("policy_path", v.to_string())) {
                            out.push(ManifestSubscription {
                                source_file: source_file.to_string(),
                                kind: "policy_path",
                                value: v.to_string(),
                            });
                        }
                    }
                }
            }
            continue;
        }
        if section == "[rule]" {
            if let Some(rest) = line.strip_prefix("RULE-SET,") {
                let target = rest.split(',').next().unwrap_or("").trim();
                if (target.starts_with("http://") || target.starts_with("https://"))
                    && seen.insert(("ruleset_url", target.to_string()))
                {
                    out.push(ManifestSubscription {
                        source_file: source_file.to_string(),
                        kind: "ruleset_url",
                        value: target.to_string(),
                    });
                }
            }
        }
    }
    out
}

fn extract_mihomo_subscriptions(source_file: &str, content: &str) -> Vec<ManifestSubscription> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for prov in super::mihomo::yaml::extract_providers(content) {
        let Some(url) = prov.url else {
            continue;
        };
        let u = url.trim();
        if !(u.starts_with("http://") || u.starts_with("https://")) {
            continue;
        }
        let kind = if prov.is_proxy {
            "proxy_provider"
        } else {
            "rule_provider"
        };
        if seen.insert((kind, u.to_string())) {
            out.push(ManifestSubscription {
                source_file: source_file.to_string(),
                kind,
                value: u.to_string(),
            });
        }
    }
    out
}

pub fn build_export_plan(active_profile_name: &str) -> ExportPlan {
    if super::is_mihomo_backend() {
        let dir = super::mihomo::config_dir();
        return build_mihomo_export_plan_in_dir(&dir, active_profile_name);
    }
    let dir = surge_profiles_dir();
    build_export_plan_in_dir(&dir, active_profile_name)
}

pub(crate) fn build_mihomo_export_plan_in_dir(
    config_dir: &Path,
    active_profile_name: &str,
) -> ExportPlan {
    let mut items = Vec::new();
    let mut subscription_count = 0usize;
    let active_clean = active_profile_name
        .trim()
        .trim_end_matches(".yaml")
        .trim_end_matches(".yml");

    let is_main_yaml = |name: &str| -> bool {
        if name.contains('/') {
            return false;
        }
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".yaml") || lower.ends_with(".yml")) {
            return false;
        }
        if !active_clean.is_empty() {
            let stem = Path::new(name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if stem.eq_ignore_ascii_case(active_clean) {
                return true;
            }
        }
        lower == "config.yaml" || lower == "config.yml"
    };

    if let Ok(entries) = fs::read_dir(config_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if path.is_file() {
                if !is_mihomo_exportable_filename(name) {
                    continue;
                }
                let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                let category = if is_main_yaml(name) {
                    ExportFileCategory::SurgeMainProfile
                } else {
                    ExportFileCategory::SurgeSubscriptionOrList
                };
                if let Ok(text) = fs::read_to_string(&path) {
                    subscription_count += extract_mihomo_subscriptions(name, &text).len();
                }
                items.push(ExportPlanItem {
                    file_name: name.to_string(),
                    source_path: path,
                    category,
                    size_bytes,
                });
            } else if path.is_dir()
                && matches!(
                    name.to_ascii_lowercase().as_str(),
                    "providers" | "ruleset" | "rules"
                )
            {
                if let Ok(sub_entries) = fs::read_dir(&path) {
                    for sub in sub_entries.flatten() {
                        let sub_path = sub.path();
                        if !sub_path.is_file() {
                            continue;
                        }
                        let Some(sub_name) = sub_path.file_name().and_then(|s| s.to_str()) else {
                            continue;
                        };
                        if !is_mihomo_exportable_filename(sub_name) {
                            continue;
                        }
                        let size_bytes = fs::metadata(&sub_path).map(|m| m.len()).unwrap_or(0);
                        items.push(ExportPlanItem {
                            file_name: format!("{name}/{sub_name}"),
                            source_path: sub_path,
                            category: ExportFileCategory::SurgeSubscriptionOrList,
                            size_bytes,
                        });
                    }
                }
            }
        }
    }

    items.sort_by(|a, b| {
        a.category
            .sort_order()
            .cmp(&b.category.sort_order())
            .then_with(|| a.file_name.cmp(&b.file_name))
    });

    ExportPlan {
        active_profile_name: active_profile_name.to_string(),
        items,
        subscription_count,
    }
}

pub(crate) fn build_export_plan_in_dir(
    profiles_dir: &Path,
    active_profile_name: &str,
) -> ExportPlan {
    let mut items = Vec::new();
    let mut subscription_count = 0usize;

    if let Ok(entries) = fs::read_dir(profiles_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !is_exportable_filename(name) {
                continue;
            }
            let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let category = classify_file(name, active_profile_name);
            if !category.is_surgepilot() {
                if let Ok(text) = fs::read_to_string(&path) {
                    subscription_count += extract_subscriptions(name, &text).len();
                }
            }
            items.push(ExportPlanItem {
                file_name: name.to_string(),
                source_path: path,
                category,
                size_bytes,
            });
        }
    }

    items.sort_by(|a, b| {
        a.category
            .sort_order()
            .cmp(&b.category.sort_order())
            .then_with(|| a.file_name.cmp(&b.file_name))
    });

    ExportPlan {
        active_profile_name: active_profile_name.to_string(),
        items,
        subscription_count,
    }
}

pub fn default_export_filename(redact_secrets: bool) -> String {
    let ts = now_unix_secs();
    let local = format_unix_local(ts);
    // "YYYY-MM-DD HH:MM:SS" -> "YYYYMMDD-HHMMSS"
    let stamp: String = local
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(14)
        .collect();
    let stamp = if stamp.len() == 14 {
        format!("{}-{}", &stamp[..8], &stamp[8..14])
    } else {
        ts.to_string()
    };
    if redact_secrets {
        format!("surge-pilot-export-{stamp}-redacted.zip")
    } else {
        format!("surge-pilot-export-{stamp}.zip")
    }
}

fn build_restore_readme(manifest: &ExportManifest) -> String {
    let mut lines = Vec::new();
    lines.push("# Surge Pilot 配置导出包".to_string());
    lines.push(String::new());
    lines.push(format!("- 导出时间：{}", manifest.exported_at_local));
    lines.push(format!("- 应用版本：v{}", manifest.app_version));
    lines.push(format!(
        "- 当前主配置：{}",
        if manifest.active_profile.is_empty() {
            "未指定"
        } else {
            &manifest.active_profile
        }
    ));
    lines.push(format!(
        "- 导出模式：{}",
        if manifest.redacted {
            "脱敏导出（仅供分享/排查）"
        } else {
            "原样导出（含私有链接与凭据，可用于恢复）"
        }
    ));
    lines.push(String::new());

    let is_mihomo_bundle = manifest.files.iter().any(|f| {
        let lower = f.file_name.to_ascii_lowercase();
        lower.ends_with(".yaml") || lower.ends_with(".yml")
    });

    if manifest.redacted {
        lines.push("## 重要提示".to_string());
        lines.push(String::new());
        lines.push(if is_mihomo_bundle {
            "此导出包已对私有链接路径、查询参数与节点凭据进行打码处理，**请勿直接覆盖到 mihomo 配置目录**。"
                .to_string()
        } else {
            "此导出包已对私有链接路径、查询参数与节点凭据进行打码处理，**请勿直接覆盖到 Surge Profiles 目录**。"
                .to_string()
        });
    } else if is_mihomo_bundle {
        lines.push("## 在另一台 Windows / mihomo 设备上恢复".to_string());
        lines.push(String::new());
        lines.push(
            "1. 打开 Surge Pilot，点击顶部「导入配置」，直接选择此 `.zip` 压缩包即可一键还原 `config.yaml`、本地 `providers/` 与策略组节点选择。"
                .to_string(),
        );
        lines.push(
            "2. 如需手动恢复，可将 `profiles/` 目录下的文件复制到目标 mihomo 配置目录并重载内核。"
                .to_string(),
        );
        lines.push("3. 此包包含私有订阅链接和节点凭据，请妥善保管，不要公开分享。".to_string());
    } else {
        lines.push("## 在另一台 Mac 上恢复".to_string());
        lines.push(String::new());
        lines.push(
            "1. 将 `profiles/` 目录中的文件复制到新电脑的 `~/Library/Application Support/Surge/Profiles/`。"
                .to_string(),
        );
        if manifest.active_profile.trim().is_empty() {
            lines.push(
                "2. 在 Surge 中确认主配置及本地模块 `SurgePilot.sgmodule` 已启用，并执行重载。"
                    .to_string(),
            );
        } else {
            lines.push(format!(
                "2. 在 Surge 中将主配置切换为 `{}`，确认本地模块 `SurgePilot.sgmodule` 已启用，并执行重载（若外部订阅尚未下载，请等待下载完成或重启 Surge 后再切换）。",
                manifest.active_profile
            ));
        }
        lines.push("3. 打开 Surge Pilot，确认规则、DNS/Host 与外部订阅正常加载。".to_string());
        lines.push("4. 此包包含私有订阅链接和节点凭据，请妥善保管，不要公开分享。".to_string());
    }

    lines.push(String::new());
    lines.push("## 包含文件".to_string());
    lines.push(String::new());
    for f in &manifest.files {
        lines.push(format!("- `{}` — {}", f.path, f.description));
    }

    if !manifest.subscriptions.is_empty() {
        lines.push(String::new());
        lines.push("## 检测到的订阅与外部规则源".to_string());
        lines.push(String::new());
        for s in &manifest.subscriptions {
            lines.push(format!(
                "- `[{}]` `{}` ({})",
                s.kind, s.value, s.source_file
            ));
        }
    }

    lines.push(String::new());
    lines.join("\n")
}

pub fn export_bundle_to_path(
    dest_zip: &Path,
    active_profile_name: &str,
    opts: &ExportOptions,
) -> Result<ExportSummary, String> {
    if super::is_mihomo_backend() {
        let config_dir = super::mihomo::config_dir();
        let selections = collect_manual_group_selections(get_live_policy_groups());
        let outbound_mode = super::mihomo::get_outbound_mode();
        return export_mihomo_bundle_from_dir_with_runtime(
            &config_dir,
            dest_zip,
            active_profile_name,
            opts,
            selections,
            outbound_mode,
        );
    }
    let profiles_dir = surge_profiles_dir();
    let selections = collect_manual_group_selections(get_live_policy_groups());
    let outbound_mode = get_live_outbound_mode();
    export_bundle_from_dir_with_runtime(
        &profiles_dir,
        dest_zip,
        active_profile_name,
        opts,
        selections,
        outbound_mode,
    )
}

#[cfg(test)]
pub(crate) fn export_mihomo_bundle_from_dir(
    config_dir: &Path,
    dest_zip: &Path,
    active_profile_name: &str,
    opts: &ExportOptions,
    policy_group_selections: BTreeMap<String, String>,
    outbound_mode: Option<String>,
) -> Result<ExportSummary, String> {
    export_mihomo_bundle_from_dir_with_runtime(
        config_dir,
        dest_zip,
        active_profile_name,
        opts,
        policy_group_selections,
        outbound_mode,
    )
}

fn export_mihomo_bundle_from_dir_with_runtime(
    config_dir: &Path,
    dest_zip: &Path,
    active_profile_name: &str,
    opts: &ExportOptions,
    policy_group_selections: BTreeMap<String, String>,
    outbound_mode: Option<String>,
) -> Result<ExportSummary, String> {
    if !opts.include_surgepilot && !opts.include_surge_profiles {
        return Err("请至少选择一类要导出的配置".to_string());
    }
    if !config_dir.is_dir() {
        return Err(format!(
            "未找到 mihomo 配置目录：{}",
            config_dir.display()
        ));
    }
    let plan = build_mihomo_export_plan_in_dir(config_dir, active_profile_name);
    write_export_bundle_from_plan(
        plan,
        dest_zip,
        active_profile_name,
        opts,
        policy_group_selections,
        outbound_mode,
        true,
    )
}

#[cfg(test)]
pub(crate) fn export_bundle_from_dir(
    profiles_dir: &Path,
    dest_zip: &Path,
    active_profile_name: &str,
    opts: &ExportOptions,
) -> Result<ExportSummary, String> {
    export_bundle_from_dir_with_runtime(
        profiles_dir,
        dest_zip,
        active_profile_name,
        opts,
        BTreeMap::new(),
        None,
    )
}

fn export_bundle_from_dir_with_runtime(
    profiles_dir: &Path,
    dest_zip: &Path,
    active_profile_name: &str,
    opts: &ExportOptions,
    policy_group_selections: BTreeMap<String, String>,
    outbound_mode: Option<String>,
) -> Result<ExportSummary, String> {
    if !opts.include_surgepilot && !opts.include_surge_profiles {
        return Err("请至少选择一类要导出的配置".to_string());
    }
    if !profiles_dir.is_dir() {
        return Err(format!(
            "未找到 Surge Profiles 目录：{}",
            profiles_dir.display()
        ));
    }

    let plan = build_export_plan_in_dir(profiles_dir, active_profile_name);
    write_export_bundle_from_plan(
        plan,
        dest_zip,
        active_profile_name,
        opts,
        policy_group_selections,
        outbound_mode,
        false,
    )
}

fn write_export_bundle_from_plan(
    plan: ExportPlan,
    dest_zip: &Path,
    active_profile_name: &str,
    opts: &ExportOptions,
    policy_group_selections: BTreeMap<String, String>,
    outbound_mode: Option<String>,
    is_mihomo: bool,
) -> Result<ExportSummary, String> {
    let selected = plan.filtered(opts);
    if selected.is_empty() {
        return Err("当前选项下没有可导出的配置文件".to_string());
    }

    let mut manifest_files = Vec::new();
    let mut subscriptions = Vec::new();
    let mut total_size_bytes = 0u64;
    let mut entries_to_pack: Vec<(String, Vec<u8>)> = Vec::new();

    for item in selected {
        let raw_bytes = fs::read(&item.source_path)
            .map_err(|e| format!("读取 {} 失败: {e}", item.file_name))?;
        let text = String::from_utf8_lossy(&raw_bytes);

        let extracted = if is_mihomo {
            extract_mihomo_subscriptions(&item.file_name, &text)
        } else {
            extract_subscriptions(&item.file_name, &text)
        };
        for mut sub in extracted {
            if opts.redact_secrets {
                sub.value = mask_config(&sub.value).trim_end().to_string();
            }
            subscriptions.push(sub);
        }

        let out_bytes = if opts.redact_secrets {
            mask_config(&text).into_bytes()
        } else {
            raw_bytes
        };

        let size = out_bytes.len() as u64;
        total_size_bytes = total_size_bytes.saturating_add(size);
        let rel_path = format!("profiles/{}", item.file_name);
        entries_to_pack.push((rel_path.clone(), out_bytes));
        manifest_files.push(ManifestFile {
            path: rel_path,
            file_name: item.file_name.clone(),
            category: item.category,
            description: item.category.description(),
            size_bytes: size,
        });
    }

    let ts = now_unix_secs();
    let manifest = ExportManifest {
        format_version: 1,
        app_version: env!("CARGO_PKG_VERSION"),
        exported_at_ts: ts,
        exported_at_local: format_unix_local(ts),
        active_profile: active_profile_name.to_string(),
        redacted: opts.redact_secrets,
        include_surgepilot: opts.include_surgepilot,
        include_surge_profiles: opts.include_surge_profiles,
        files: manifest_files,
        subscriptions,
        policy_group_selections,
        outbound_mode: outbound_mode.and_then(|m| sanitize_outbound_mode(&m)),
    };

    let manifest_json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("生成 manifest.json 失败: {e}"))?;
    entries_to_pack.push(("manifest.json".to_string(), manifest_json));
    entries_to_pack.push((
        "RESTORE.md".to_string(),
        build_restore_readme(&manifest).into_bytes(),
    ));

    // Ensure destination parent exists and normalize `.zip` extension
    let mut final_dest = dest_zip.to_path_buf();
    let has_zip_ext = final_dest
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
    if !has_zip_ext {
        let name = final_dest
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("surge-pilot-export");
        final_dest.set_file_name(format!("{name}.zip"));
    }

    let parent = final_dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("创建目标目录失败: {e}"))?;

    // Build zip to a sibling temp path so existing files aren't appended to or corrupted on error
    let temp_zip_name = format!(".surge-pilot-export-{}-{}.tmp.zip", std::process::id(), ts);
    let temp_zip = parent.join(temp_zip_name);
    if temp_zip.exists() {
        let _ = fs::remove_file(&temp_zip);
    }

    // Use the zip crate instead of Info-ZIP `zip` so UTF-8 filenames get the UTF-8 flag
    // (bit 11) set, and avoid shell wildcard pitfalls entirely.
    let write_result = (|| -> Result<(), String> {
        let file = fs::File::create(&temp_zip).map_err(|e| format!("创建导出压缩包失败: {e}"))?;
        let mut writer = zip::ZipWriter::new(file);
        let entry_opts = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(if opts.redact_secrets { 0o644 } else { 0o600 });
        for (name, bytes) in &entries_to_pack {
            writer
                .start_file(name.as_str(), entry_opts)
                .map_err(|e| format!("写入压缩条目 {name} 失败: {e}"))?;
            writer
                .write_all(bytes)
                .map_err(|e| format!("压缩 {name} 失败: {e}"))?;
        }
        writer
            .finish()
            .map_err(|e| format!("完成 zip 打包失败: {e}"))?;
        Ok(())
    })();

    if let Err(e) = write_result {
        let _ = fs::remove_file(&temp_zip);
        return Err(e);
    }

    #[cfg(unix)]
    if !opts.redact_secrets {
        let _ = fs::set_permissions(&temp_zip, fs::Permissions::from_mode(0o600));
    }

    fs::rename(&temp_zip, &final_dest).map_err(|e| {
        let _ = fs::remove_file(&temp_zip);
        format!("保存导出文件失败: {e}")
    })?;

    Ok(ExportSummary {
        output_path: final_dest,
        file_count: manifest.files.len(),
        total_size_bytes,
        redacted: opts.redact_secrets,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportPlanItem {
    pub file_name: String,
    pub rel_path: String,
    pub size_bytes: u64,
    pub category: ExportFileCategory,
    pub already_exists: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportPlan {
    pub zip_path: PathBuf,
    pub app_version: String,
    pub exported_at_local: String,
    pub active_profile: String,
    pub redacted: bool,
    pub has_manifest: bool,
    pub items: Vec<ImportPlanItem>,
    pub policy_group_selections: BTreeMap<String, String>,
    pub outbound_mode: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportSummary {
    pub restored_files: Vec<String>,
    pub safety_backup_name: String,
    pub reloaded_surge: bool,
    pub switched_profile: Option<String>,
    /// Non-fatal follow-up issues (e.g. Surge could not switch to the exported main
    /// profile even after deferring unreachable subscriptions).
    pub warnings: Vec<String>,
    /// Non-blocking notes (e.g. individual saved node choices whose nodes are not in
    /// the current subscription yet). Never blocks the success UI.
    pub notes: Vec<String>,
    /// Remote `#!include` subscription URLs that could not be downloaded and were
    /// temporarily commented out in the main profile so import could still succeed.
    pub deferred_subscriptions: Vec<String>,
}

#[derive(Deserialize)]
struct ImportManifest {
    #[serde(default)]
    app_version: String,
    #[serde(default)]
    exported_at_local: String,
    #[serde(default)]
    active_profile: String,
    #[serde(default)]
    redacted: bool,
    #[serde(default)]
    files: Vec<ImportManifestFile>,
    #[serde(default)]
    policy_group_selections: BTreeMap<String, String>,
    #[serde(default)]
    outbound_mode: Option<String>,
}

#[derive(Deserialize)]
struct ImportManifestFile {
    #[serde(default)]
    file_name: String,
    #[serde(default)]
    size_bytes: u64,
}

fn is_safe_profile_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && name != "."
        && name != ".."
        && is_exportable_filename(name)
}

fn open_zip_archive(zip_path: &Path) -> Result<zip::ZipArchive<fs::File>, String> {
    if !zip_path.is_file() {
        return Err(format!("未找到导出包文件：{}", zip_path.display()));
    }
    let file = fs::File::open(zip_path).map_err(|e| format!("打开导出包失败: {e}"))?;
    zip::ZipArchive::new(file)
        .map_err(|e| format!("无法读取 .zip 文件，请确认是有效的 Surge Pilot 导出包：{e}"))
}

/// Decodes an entry's filename from raw bytes. macOS Info-ZIP `zip` stores raw UTF-8
/// bytes without the UTF-8 flag; `ZipFile::name()` alone would misread those as CP437.
pub(crate) fn decode_zip_entry_name(
    raw: &[u8],
    fallback: zip::result::ZipResult<std::borrow::Cow<'_, str>>,
) -> String {
    if let Ok(utf8) = std::str::from_utf8(raw) {
        return utf8.to_string();
    }
    fallback
        .map(|s| s.into_owned())
        .unwrap_or_else(|_| String::from_utf8_lossy(raw).into_owned())
}

fn zip_entry_names_and_sizes(
    archive: &zip::ZipArchive<fs::File>,
) -> Result<Vec<(String, u64)>, String> {
    let mut out = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index_data(i)
            .map_err(|e| format!("读取压缩包目录失败: {e}"))?;
        let name = decode_zip_entry_name(entry.name_raw(), entry.name());
        if name.contains('\0') {
            return Err("压缩包内包含非法文件名，已拒绝导入".to_string());
        }
        out.push((name, entry.size()));
    }
    Ok(out)
}

/// Reads a single entry by exact name match (never glob/wildcard matching).
fn read_zip_entry_exact(
    archive: &mut zip::ZipArchive<fs::File>,
    target: &str,
) -> Result<Vec<u8>, String> {
    for i in 0..archive.len() {
        let name = {
            let entry = archive
                .by_index_data(i)
                .map_err(|e| format!("读取压缩包目录失败: {e}"))?;
            if entry.is_dir() {
                continue;
            }
            decode_zip_entry_name(entry.name_raw(), entry.name())
        };
        if name == target {
            let mut file = archive
                .by_index(i)
                .map_err(|e| format!("读取压缩包内 {target} 失败: {e}"))?;
            let mut buf = Vec::with_capacity(file.size().min(64 * 1024 * 1024) as usize);
            file.read_to_end(&mut buf)
                .map_err(|e| format!("解压 {target} 失败: {e}"))?;
            return Ok(buf);
        }
    }
    Err(format!("读取压缩包内 {target} 失败：未找到该条目"))
}

pub fn inspect_import_bundle(zip_path: &Path) -> Result<ImportPlan, String> {
    let profiles_dir = surge_profiles_dir();
    inspect_import_bundle_against_dir(zip_path, &profiles_dir)
}

pub(crate) fn inspect_import_bundle_against_dir(
    zip_path: &Path,
    profiles_dir: &Path,
) -> Result<ImportPlan, String> {
    let mut archive = open_zip_archive(zip_path)?;
    let entries = zip_entry_names_and_sizes(&archive)?;
    for (name, _) in &entries {
        if name.starts_with('/')
            || name.starts_with('\\')
            || name.split(['/', '\\']).any(|seg| seg == "..")
        {
            return Err("压缩包内包含不安全路径，已拒绝导入".to_string());
        }
    }

    let has_manifest = entries.iter().any(|(e, _)| e == "manifest.json");
    let manifest = if has_manifest {
        let bytes = read_zip_entry_exact(&mut archive, "manifest.json")?;
        let parsed: ImportManifest =
            serde_json::from_slice(&bytes).map_err(|e| format!("manifest.json 解析失败: {e}"))?;
        Some(parsed)
    } else {
        None
    };

    let active_profile = manifest
        .as_ref()
        .map(|m| m.active_profile.clone())
        .unwrap_or_default();
    let mut items = Vec::new();
    let mut seen_names = HashSet::new();

    for (entry, zip_size) in &entries {
        let Some(name) = entry.strip_prefix("profiles/") else {
            continue;
        };
        if !is_safe_profile_filename(name) || !seen_names.insert(name.to_string()) {
            continue;
        }
        let size_bytes = manifest
            .as_ref()
            .and_then(|m| m.files.iter().find(|f| f.file_name == name))
            .map(|f| f.size_bytes)
            .unwrap_or(*zip_size);
        let category = classify_file(name, &active_profile);
        let already_exists = profiles_dir.join(name).exists();
        items.push(ImportPlanItem {
            file_name: name.to_string(),
            rel_path: entry.clone(),
            size_bytes,
            category,
            already_exists,
        });
    }

    if items.is_empty() {
        return Err(
            "导出包中没有可导入的 Surge 配置文件（profiles/*.conf|.dconf|.sgmodule|.list）"
                .to_string(),
        );
    }

    items.sort_by(|a, b| {
        a.category
            .sort_order()
            .cmp(&b.category.sort_order())
            .then_with(|| a.file_name.cmp(&b.file_name))
    });

    Ok(ImportPlan {
        zip_path: zip_path.to_path_buf(),
        app_version: manifest
            .as_ref()
            .map(|m| m.app_version.clone())
            .unwrap_or_default(),
        exported_at_local: manifest
            .as_ref()
            .map(|m| m.exported_at_local.clone())
            .unwrap_or_default(),
        active_profile,
        redacted: manifest.as_ref().is_some_and(|m| m.redacted),
        has_manifest,
        items,
        policy_group_selections: manifest
            .as_ref()
            .map(|m| m.policy_group_selections.clone())
            .unwrap_or_default(),
        outbound_mode: manifest.as_ref().and_then(|m| m.outbound_mode.clone()),
    })
}

pub fn import_bundle_to_live(
    zip_path: &Path,
    selected_files: &[String],
) -> Result<ImportSummary, String> {
    let profiles_dir = surge_profiles_dir();
    let backups_root = managed_backups_dir();
    import_bundle_into_dir(
        zip_path,
        &profiles_dir,
        &backups_root,
        selected_files,
        has_surge_cli(),
    )
}

pub(crate) fn import_bundle_into_dir(
    zip_path: &Path,
    profiles_dir: &Path,
    backups_root: &Path,
    selected_files: &[String],
    reload_surge: bool,
) -> Result<ImportSummary, String> {
    let plan = inspect_import_bundle_against_dir(zip_path, profiles_dir)?;
    if plan.redacted {
        return Err(
            "此导出包为脱敏模式，包含打码后的私有链接与凭据，已阻止导入以免覆盖真实配置"
                .to_string(),
        );
    }
    if selected_files.is_empty() {
        return Err("请至少选择一个要导入的配置文件".to_string());
    }

    let mut targets = Vec::new();
    for name in selected_files {
        if !is_safe_profile_filename(name) {
            return Err(format!("非法文件名：{name}"));
        }
        let Some(item) = plan.items.iter().find(|i| &i.file_name == name) else {
            return Err(format!("导出包中未找到文件：{name}"));
        };
        targets.push(item.clone());
    }

    fs::create_dir_all(profiles_dir).map_err(|e| format!("创建 Surge Profiles 目录失败: {e}"))?;

    // Extract selected files into memory after verifying zip safety
    let mut archive = open_zip_archive(zip_path)?;
    let mut payloads: Vec<(PathBuf, String, Vec<u8>)> = Vec::with_capacity(targets.len());
    for item in &targets {
        let bytes = read_zip_entry_exact(&mut archive, &item.rel_path)?;
        payloads.push((
            profiles_dir.join(&item.file_name),
            item.file_name.clone(),
            bytes,
        ));
    }
    drop(archive);

    // Create PreRestore_<nanos> safety snapshot before mutating live Profiles
    let safety_backup_name = if profiles_dir.is_dir()
        && fs::read_dir(profiles_dir).is_ok_and(|mut d| d.next().is_some())
    {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let name = format!("PreRestore_{nanos}");
        let created = create_backup_from_dir(profiles_dir, backups_root, "导入配置前自动保护")?;
        let actual_path = backups_root.join(&created);
        let target_path = backups_root.join(&name);
        if fs::rename(&actual_path, &target_path).is_ok() {
            name
        } else {
            created
        }
    } else {
        String::new()
    };

    let mut originals: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::with_capacity(payloads.len());
    for (dst, _, _) in &payloads {
        let prev = fs::read(dst).ok();
        originals.push((dst.clone(), prev));
    }

    let mut restored_files = Vec::with_capacity(payloads.len());
    for (dst, name, bytes) in &payloads {
        if let Err(e) = atomic_write(dst, bytes) {
            rollback_files(&originals);
            return Err(format!("写入 {name} 失败，已尝试回滚：{e}"));
        }
        restored_files.push(name.clone());
    }

    let mut reloaded_surge = false;
    let mut warnings: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut deferred_subscriptions: Vec<String> = Vec::new();
    let mut switched_profile: Option<String> = None;
    if reload_surge {
        // Local modules placed in Profiles/ are disabled by default in Surge. Surge Pilot's
        // live draft check requires SurgePilot.sgmodule to be enabled (`Enabled: yes`).
        if profiles_dir.join(SURGEPILOT_MODULE_FILE).is_file() {
            match Command::new(SURGE_CLI_PATH)
                .args(["module", "enable", "Surge Pilot 路由覆写"])
                .output()
            {
                Ok(out) if out.status.success() => {}
                Ok(out) => warnings.push(format!(
                    "已写入文件，但启用 SurgePilot 本地模块失败：{}",
                    short_cli_message(&out.stderr)
                )),
                Err(e) => warnings.push(format!("调用 surge-cli 启用本地模块失败：{e}")),
            }
        }

        let target_profile = sanitize_active_profile_name(&plan.active_profile).filter(|name| {
            is_safe_profile_filename(&format!("{name}.conf"))
                && profiles_dir.join(format!("{name}.conf")).is_file()
        });

        let mut on_target_profile = true;
        if let Some(target) = &target_profile {
            let target_conf = profiles_dir.join(format!("{target}.conf"));
            let try_switch_and_reload = |reloaded: &mut bool| -> bool {
                if !switch_live_profile_and_verify(target) {
                    return false;
                }
                match Command::new(SURGE_CLI_PATH).arg("reload").output() {
                    Ok(o) if o.status.success() => {
                        *reloaded = true;
                        get_live_active_profile_name().as_deref() == Some(target.as_str())
                    }
                    _ => false,
                }
            };

            let mut ok = try_switch_and_reload(&mut reloaded_surge);
            if !ok {
                // Surge's linked-profile download queue can wedge after repeated failures;
                // restarting the engine once clears it and retries pending downloads.
                let _ = Command::new(SURGE_CLI_PATH).arg("restart-engine").output();
                ok = try_switch_and_reload(&mut reloaded_surge);
            }

            if !ok {
                // Subscription still unreachable: comment out remote #!include lines with a
                // recoverable marker so the main profile loads and import succeeds.
                let original_text = fs::read_to_string(&target_conf).unwrap_or_default();
                let (deferred_text, urls) = defer_remote_includes(&original_text);
                if !urls.is_empty() {
                    if atomic_write(&target_conf, deferred_text.as_bytes()).is_ok()
                        && try_switch_and_reload(&mut reloaded_surge)
                    {
                        deferred_subscriptions = urls;
                        ok = true;
                    } else {
                        let _ = atomic_write(&target_conf, original_text.as_bytes());
                    }
                }
            }

            on_target_profile =
                ok && get_live_active_profile_name().as_deref() == Some(target.as_str());
            if !on_target_profile {
                let current = get_live_active_profile_name().unwrap_or_else(|| "未知".into());
                warnings.push(format!(
                    "未能切换主配置为「{target}」（当前仍为「{current}」），已写入的配置文件已保留。"
                ));
            }
        } else {
            match Command::new(SURGE_CLI_PATH).arg("reload").output() {
                Ok(o) if o.status.success() => reloaded_surge = true,
                Ok(o) => {
                    rollback_files(&originals);
                    return Err(format!(
                        "Surge 重载失败，已回滚原配置：{}",
                        short_cli_message(&o.stderr)
                    ));
                }
                Err(e) => {
                    rollback_files(&originals);
                    return Err(format!("调用 surge-cli 重载失败，已回滚原配置：{e}"));
                }
            }
        }

        // Restore outbound mode and manual policy group selections only when the
        // expected profile is actually loaded and Surge reloaded successfully.
        if on_target_profile && reloaded_surge {
            if let Some(mode) = plan
                .outbound_mode
                .as_deref()
                .and_then(sanitize_outbound_mode)
            {
                match Command::new(SURGE_CLI_PATH)
                    .args(["mode", "set", &mode])
                    .output()
                {
                    Ok(out) if out.status.success() => {}
                    Ok(out) => notes.push(format!(
                        "出站模式（{mode}）未设置成功：{}",
                        short_cli_message(&out.stderr)
                    )),
                    Err(e) => notes.push(format!("调用 surge-cli 设置出站模式失败：{e}")),
                }
            }

            if !plan.policy_group_selections.is_empty() {
                let live_groups = get_live_policy_groups();
                let mut failed = Vec::new();
                for (group, policy) in &plan.policy_group_selections {
                    if group.trim().is_empty()
                        || policy.trim().is_empty()
                        || group.contains('\0')
                        || policy.contains('\0')
                    {
                        continue;
                    }
                    let Some(info) = live_groups.iter().find(|g| &g.id == group) else {
                        continue;
                    };
                    if !is_manual_select_kind(&info.kind) {
                        continue;
                    }
                    match Command::new(SURGE_CLI_PATH)
                        .args(["policy-group", "set", group, policy])
                        .output()
                    {
                        Ok(out) if out.status.success() => {}
                        _ => failed.push(group.clone()),
                    }
                }

                if !failed.is_empty() {
                    notes.push(format!(
                        "以下策略组的节点选择未恢复（对应节点可能暂不在订阅中）：{}",
                        failed.join("、")
                    ));
                }
            }
        }

        switched_profile = target_profile.filter(|t| {
            on_target_profile && get_live_active_profile_name().as_deref() == Some(t.as_str())
        });
    }

    Ok(ImportSummary {
        restored_files,
        safety_backup_name,
        reloaded_surge,
        switched_profile,
        warnings,
        notes,
        deferred_subscriptions,
    })
}

pub const DEFERRED_INCLUDE_MARKER: &str = "# SurgePilot-DEFERRED-INCLUDE: ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeferredSubscription {
    pub file_name: String,
    pub line_index: usize,
    pub original_url: String,
}

fn short_cli_message(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    let t = s.trim();
    t.chars().take(160).collect()
}

fn remote_include_url(trimmed_line: &str) -> Option<&str> {
    let rest = trimmed_line.strip_prefix("#!include")?.trim();
    let url = rest.split_whitespace().next().unwrap_or("");
    if url.starts_with("http://") || url.starts_with("https://") {
        Some(url)
    } else {
        None
    }
}

/// Comments out remote `#!include` lines so Surge can load the profile without needing
/// to download those linked profiles first. Local `#!include` files are left untouched.
fn defer_remote_includes(text: &str) -> (String, Vec<String>) {
    let mut out = Vec::new();
    let mut urls = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(url) = remote_include_url(trimmed) {
            out.push(format!("{DEFERRED_INCLUDE_MARKER}{}", trimmed.trim_end()));
            urls.push(url.to_string());
        } else {
            out.push(line.to_string());
        }
    }
    let mut joined = out.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    (joined, urls)
}

fn parse_deferred_lines(file_name: &str, text: &str) -> Vec<DeferredSubscription> {
    let mut out = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let Some(orig) = line.trim().strip_prefix(DEFERRED_INCLUDE_MARKER) else {
            continue;
        };
        if let Some(url) = remote_include_url(orig.trim()) {
            out.push(DeferredSubscription {
                file_name: file_name.to_string(),
                line_index: idx,
                original_url: url.to_string(),
            });
        }
    }
    out
}

fn deferred_line_replaced(
    text: &str,
    line_index: usize,
    expected_url: &str,
    new_url: Option<&str>,
) -> Result<String, String> {
    let target_url = match new_url {
        Some(u) => {
            let u = u.trim();
            if !(u.starts_with("http://") || u.starts_with("https://"))
                || u.chars().any(|c| c.is_whitespace() || c == '\0')
            {
                return Err(
                    "请输入以 http:// 或 https:// 开头的有效链接（不能包含空格）".to_string(),
                );
            }
            u.to_string()
        }
        None => expected_url.to_string(),
    };

    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some(line) = lines.get_mut(line_index) else {
        return Err("配置内容已变化，请刷新后重试".to_string());
    };
    let matched = line
        .trim()
        .strip_prefix(DEFERRED_INCLUDE_MARKER)
        .and_then(|orig| remote_include_url(orig.trim()))
        == Some(expected_url);
    if !matched {
        return Err("该暂缓订阅已变化或已恢复，请刷新后重试".to_string());
    }
    *line = format!("#!include {target_url}");
    let mut joined = lines.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    Ok(joined)
}

pub fn list_deferred_subscriptions(active_profile_name: &str) -> Vec<DeferredSubscription> {
    if !is_safe_profile_filename(&format!("{active_profile_name}.conf")) {
        return Vec::new();
    }
    let path = surge_profiles_dir().join(format!("{active_profile_name}.conf"));
    fs::read_to_string(path)
        .map(|text| parse_deferred_lines(&format!("{active_profile_name}.conf"), &text))
        .unwrap_or_default()
}

/// Re-enables (`new_url: None`) or replaces a deferred subscription line in the active
/// main profile, then restarts the engine so Surge downloads it immediately. Rolls back
/// on failure so the currently running profile stays intact.
pub fn apply_deferred_subscription_change(
    active_profile_name: &str,
    line_index: usize,
    expected_url: &str,
    new_url: Option<String>,
) -> Result<Vec<DeferredSubscription>, String> {
    let file_name = format!("{active_profile_name}.conf");
    if active_profile_name.trim().is_empty() || !is_safe_profile_filename(&file_name) {
        return Err("主配置名称无效".to_string());
    }
    let profiles_dir = surge_profiles_dir();
    let path = profiles_dir.join(&file_name);
    let original = fs::read(&path).map_err(|e| format!("读取主配置失败: {e}"))?;
    let next_text = deferred_line_replaced(
        &String::from_utf8_lossy(&original),
        line_index,
        expected_url,
        new_url.as_deref(),
    )?;

    create_backup_from_dir(&profiles_dir, &managed_backups_dir(), "恢复/替换暂缓订阅前")
        .map_err(|e| format!("创建备份失败: {e}"))?;
    atomic_write(&path, next_text.as_bytes()).map_err(|e| format!("写入主配置失败: {e}"))?;

    let _ = Command::new(SURGE_CLI_PATH).arg("restart-engine").output();

    let mut activated = false;
    for _ in 0..25 {
        std::thread::sleep(Duration::from_millis(800));
        if get_live_active_profile_name().as_deref() != Some(active_profile_name) {
            continue;
        }
        if let Ok(check) = Command::new(SURGE_CLI_PATH)
            .arg("--check")
            .arg(&path)
            .output()
        {
            if check.status.success() {
                activated = true;
                break;
            }
        }
    }

    if !activated {
        let _ = atomic_write(&path, &original);
        let _ = Command::new(SURGE_CLI_PATH).arg("restart-engine").output();
        return Err(
            "新订阅链接暂时无法下载或未通过校验，已恢复为暂缓状态（主配置保持运行）".to_string(),
        );
    }

    let _ = Command::new(SURGE_CLI_PATH).arg("reload").output();
    Ok(list_deferred_subscriptions(active_profile_name))
}

fn is_manual_select_kind(kind: &str) -> bool {
    kind.contains("手动选择") || kind.to_ascii_lowercase().contains("select")
}

fn collect_manual_group_selections(groups: Vec<PolicyGroup>) -> BTreeMap<String, String> {
    groups
        .into_iter()
        .filter(|g| {
            is_manual_select_kind(&g.kind) && !g.id.is_empty() && !g.selected_node.is_empty()
        })
        .map(|g| (g.id, g.selected_node))
        .collect()
}

fn sanitize_outbound_mode(raw: &str) -> Option<String> {
    let m = raw.trim().to_ascii_lowercase();
    match m.as_str() {
        "rule" | "direct" | "proxy" | "global" => Some(m),
        _ => None,
    }
}

fn parse_outbound_mode(text: &str) -> Option<String> {
    let first = text.lines().next()?.trim();
    let raw = first.strip_prefix("Mode:").unwrap_or(first);
    sanitize_outbound_mode(raw)
}

fn get_live_outbound_mode() -> Option<String> {
    if !has_surge_cli() {
        return None;
    }
    let out = Command::new(SURGE_CLI_PATH)
        .args(["mode", "get"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_outbound_mode(&String::from_utf8_lossy(&out.stdout))
}

fn sanitize_active_profile_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let name = trimmed.strip_suffix(".conf").unwrap_or(trimmed).trim();
    if name.is_empty() || name.contains(['/', '\\', '\0']) || name.starts_with('.') {
        None
    } else {
        Some(name.to_string())
    }
}

/// `surge-cli switch-profile` returns `success` before Surge finishes loading. Surge
/// silently falls back to the previous profile when linked external profiles cannot
/// be downloaded, so verify via `profile current` over a stability window.
fn switch_live_profile_and_verify(target: &str) -> bool {
    if get_live_active_profile_name().as_deref() == Some(target) {
        return true;
    }
    match Command::new(SURGE_CLI_PATH)
        .args(["switch-profile", target])
        .output()
    {
        Ok(out) if out.status.success() => {}
        _ => return false,
    }
    let mut stable_checks = 0u8;
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(250));
        if get_live_active_profile_name().as_deref() == Some(target) {
            stable_checks += 1;
            if stable_checks >= 6 {
                return true;
            }
        } else {
            stable_checks = 0;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_profiles(dir: &Path) {
        fs::write(
            dir.join("AI - DNS Proxy.conf"),
            "[General]\nencrypted-dns-server = https://1.1.1.1/dns-query\n\
             [Proxy]\nNode = ss, 1.2.3.4, 443, password=supersecret, obfs=http\n\
             #!include https://user:pw@sub.example.com/api/v1/subscribe?token=abc123\n\
             [Proxy Group]\nProxy = select, policy-path=providers.list\n\
             [Rule]\n#!include SurgePilot.dconf\n\
             RULE-SET,https://rules.example.com/ai.list?key=xyz,Proxy\n\
             [Host]\n#!include SurgePilot-Host.dconf\n",
        )
        .unwrap();
        fs::write(
            dir.join("SurgePilot.dconf"),
            "[Rule]\nDOMAIN-SUFFIX,openai.com,Proxy\nFINAL,DIRECT\n",
        )
        .unwrap();
        fs::write(
            dir.join("SurgePilot-Host.dconf"),
            "*.internal = server:10.0.0.1\n",
        )
        .unwrap();
        fs::write(
            dir.join("SurgePilot.sgmodule"),
            "#!name=SurgePilot\n[Rule]\nDOMAIN,example.com,DIRECT\n",
        )
        .unwrap();
        fs::write(
            dir.join("providers.list"),
            "HongKong = ss, 5.6.7.8, 443, password=listsecret\n",
        )
        .unwrap();
        // Ignored files
        fs::write(dir.join("old.conf.bak"), "ignored").unwrap();
        fs::write(dir.join(".hidden.conf"), "ignored").unwrap();
    }

    fn unzip_read(zip_path: &Path, entry: &str) -> String {
        let file = fs::File::open(zip_path).expect("open zip file");
        let mut archive = zip::ZipArchive::new(file).expect("valid zip archive");
        let mut entry_file = archive
            .by_name(entry)
            .unwrap_or_else(|_| panic!("zip entry not found: {entry}"));
        let mut buf = String::new();
        entry_file.read_to_string(&mut buf).expect("read zip entry");
        buf
    }

    #[test]
    fn plan_classifies_files_and_counts_subscriptions() {
        let dir = tempfile::tempdir().unwrap();
        seed_profiles(dir.path());

        let plan = build_export_plan_in_dir(dir.path(), "AI - DNS Proxy");
        let names: Vec<&str> = plan.items.iter().map(|i| i.file_name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "SurgePilot.dconf",
                "SurgePilot-Host.dconf",
                "SurgePilot.sgmodule",
                "AI - DNS Proxy.conf",
                "providers.list",
            ]
        );
        assert_eq!(plan.subscription_count, 3);
    }

    #[test]
    fn export_full_bundle_preserves_secrets_and_sets_0600() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        seed_profiles(src.path());
        let dest = out_dir.path().join("full-export.zip");

        let summary = export_bundle_from_dir(
            src.path(),
            &dest,
            "AI - DNS Proxy",
            &ExportOptions {
                include_surgepilot: true,
                include_surge_profiles: true,
                redact_secrets: false,
            },
        )
        .unwrap();

        assert_eq!(summary.file_count, 5);
        assert!(!summary.redacted);
        #[cfg(unix)]
        {
            let mode = fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let main_conf = unzip_read(&dest, "profiles/AI - DNS Proxy.conf");
        assert!(main_conf.contains("password=supersecret"));
        assert!(main_conf.contains("token=abc123"));

        let manifest = unzip_read(&dest, "manifest.json");
        assert!(manifest.contains("\"redacted\": false"));
        assert!(manifest.contains("token=abc123"));

        let readme = unzip_read(&dest, "RESTORE.md");
        assert!(readme.contains("在另一台 Mac 上恢复"));
    }

    #[test]
    fn export_redacted_bundle_masks_credentials_and_private_urls() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        seed_profiles(src.path());
        let dest = out_dir.path().join("redacted-export");

        let summary = export_bundle_from_dir(
            src.path(),
            &dest,
            "AI - DNS Proxy",
            &ExportOptions {
                include_surgepilot: true,
                include_surge_profiles: true,
                redact_secrets: true,
            },
        )
        .unwrap();

        assert!(summary.redacted);
        assert_eq!(
            summary.output_path,
            out_dir.path().join("redacted-export.zip")
        );

        let main_conf = unzip_read(&summary.output_path, "profiles/AI - DNS Proxy.conf");
        assert!(!main_conf.contains("supersecret"));
        assert!(!main_conf.contains("abc123"));
        assert!(!main_conf.contains("key=xyz"));
        assert!(!main_conf.contains("user:pw"));

        let list = unzip_read(&summary.output_path, "profiles/providers.list");
        assert!(!list.contains("listsecret"));

        let manifest = unzip_read(&summary.output_path, "manifest.json");
        assert!(manifest.contains("\"redacted\": true"));
        assert!(!manifest.contains("abc123"));
        assert!(!manifest.contains("key=xyz"));

        let readme = unzip_read(&summary.output_path, "RESTORE.md");
        assert!(readme.contains("请勿直接覆盖"));
    }

    #[test]
    fn export_scope_filters_only_surgepilot_files() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        seed_profiles(src.path());
        let dest = out_dir.path().join("sp-only.zip");

        let summary = export_bundle_from_dir(
            src.path(),
            &dest,
            "AI - DNS Proxy",
            &ExportOptions {
                include_surgepilot: true,
                include_surge_profiles: false,
                redact_secrets: false,
            },
        )
        .unwrap();

        assert_eq!(summary.file_count, 3);
        let manifest = unzip_read(&dest, "manifest.json");
        assert!(manifest.contains("SurgePilot.dconf"));
        assert!(manifest.contains("SurgePilot-Host.dconf"));
        assert!(manifest.contains("SurgePilot.sgmodule"));
        assert!(!manifest.contains("AI - DNS Proxy.conf"));
        assert!(!manifest.contains("providers.list"));
    }

    #[test]
    fn inspect_and_import_full_bundle_creates_safety_backup() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let dst_profiles = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        seed_profiles(src.path());
        fs::write(dst_profiles.path().join("SurgePilot.dconf"), "OLD_RULES\n").unwrap();

        let zip_path = out_dir.path().join("full.zip");
        export_bundle_from_dir(
            src.path(),
            &zip_path,
            "AI - DNS Proxy",
            &ExportOptions::default(),
        )
        .unwrap();

        let plan = inspect_import_bundle_against_dir(&zip_path, dst_profiles.path()).unwrap();
        assert!(!plan.redacted);
        assert!(plan.has_manifest);
        assert_eq!(plan.items.len(), 5);
        assert!(
            plan.items
                .iter()
                .find(|i| i.file_name == "SurgePilot.dconf")
                .unwrap()
                .already_exists
        );
        assert!(
            !plan
                .items
                .iter()
                .find(|i| i.file_name == "providers.list")
                .unwrap()
                .already_exists
        );

        let selected: Vec<String> = plan.items.iter().map(|i| i.file_name.clone()).collect();
        let summary = import_bundle_into_dir(
            &zip_path,
            dst_profiles.path(),
            backups.path(),
            &selected,
            false,
        )
        .unwrap();

        assert_eq!(summary.restored_files.len(), 5);
        assert!(summary.safety_backup_name.starts_with("PreRestore_"));
        assert_eq!(
            fs::read_to_string(
                backups
                    .path()
                    .join(&summary.safety_backup_name)
                    .join("SurgePilot.dconf")
            )
            .unwrap(),
            "OLD_RULES\n"
        );
        assert!(
            fs::read_to_string(dst_profiles.path().join("AI - DNS Proxy.conf"))
                .unwrap()
                .contains("password=supersecret")
        );
    }

    #[test]
    fn import_rejects_redacted_bundle() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let dst_profiles = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        seed_profiles(src.path());

        let zip_path = out_dir.path().join("redacted.zip");
        export_bundle_from_dir(
            src.path(),
            &zip_path,
            "AI - DNS Proxy",
            &ExportOptions {
                include_surgepilot: true,
                include_surge_profiles: true,
                redact_secrets: true,
            },
        )
        .unwrap();

        let plan = inspect_import_bundle_against_dir(&zip_path, dst_profiles.path()).unwrap();
        assert!(plan.redacted);

        let err = import_bundle_into_dir(
            &zip_path,
            dst_profiles.path(),
            backups.path(),
            &["SurgePilot.dconf".to_string()],
            false,
        )
        .unwrap_err();
        assert!(err.contains("脱敏"));
        assert!(!dst_profiles.path().join("SurgePilot.dconf").exists());
    }

    #[test]
    fn import_supports_selective_restore() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let dst_profiles = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        seed_profiles(src.path());

        let zip_path = out_dir.path().join("full.zip");
        export_bundle_from_dir(
            src.path(),
            &zip_path,
            "AI - DNS Proxy",
            &ExportOptions::default(),
        )
        .unwrap();

        let summary = import_bundle_into_dir(
            &zip_path,
            dst_profiles.path(),
            backups.path(),
            &["SurgePilot-Host.dconf".to_string()],
            false,
        )
        .unwrap();

        assert_eq!(summary.restored_files, vec!["SurgePilot-Host.dconf"]);
        assert!(summary.safety_backup_name.is_empty());
        assert!(dst_profiles.path().join("SurgePilot-Host.dconf").exists());
        assert!(!dst_profiles.path().join("SurgePilot.dconf").exists());
        assert!(summary.warnings.is_empty());
    }

    #[test]
    fn non_ascii_filenames_roundtrip_without_question_marks_or_collisions() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let dst_profiles = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();

        fs::write(src.path().join("小飞象.conf"), "XFX_CONTENT").unwrap();
        // Same UTF-8 byte length as 小飞象 (3 CJK chars = 9 bytes): used to collapse into ?????????.conf
        fs::write(src.path().join("订阅猫.conf"), "SUB_CAT_CONTENT").unwrap();
        fs::write(src.path().join("日本語.list"), "JA_LIST").unwrap();

        let zip_path = out_dir.path().join("cn.zip");
        export_bundle_from_dir(src.path(), &zip_path, "小飞象", &ExportOptions::default()).unwrap();

        // New zip writer sets UTF-8 flag so Info-ZIP / Python also decode names properly.
        let archive = open_zip_archive(&zip_path).unwrap();
        let names = zip_entry_names_and_sizes(&archive).unwrap();
        drop(archive);
        assert!(names.iter().any(|(n, _)| n == "profiles/小飞象.conf"));

        let plan = inspect_import_bundle_against_dir(&zip_path, dst_profiles.path()).unwrap();
        let file_names: Vec<&str> = plan.items.iter().map(|i| i.file_name.as_str()).collect();
        assert!(file_names.contains(&"小飞象.conf"), "got {file_names:?}");
        assert!(file_names.contains(&"订阅猫.conf"), "got {file_names:?}");
        assert!(file_names.contains(&"日本語.list"), "got {file_names:?}");
        assert!(!file_names.iter().any(|n| n.contains('?')));

        let selected: Vec<String> = plan.items.iter().map(|i| i.file_name.clone()).collect();
        import_bundle_into_dir(
            &zip_path,
            dst_profiles.path(),
            backups.path(),
            &selected,
            false,
        )
        .unwrap();

        assert_eq!(
            fs::read_to_string(dst_profiles.path().join("小飞象.conf")).unwrap(),
            "XFX_CONTENT"
        );
        assert_eq!(
            fs::read_to_string(dst_profiles.path().join("订阅猫.conf")).unwrap(),
            "SUB_CAT_CONTENT"
        );
        assert_eq!(
            fs::read_to_string(dst_profiles.path().join("日本語.list")).unwrap(),
            "JA_LIST"
        );
    }

    #[test]
    fn legacy_unflagged_utf8_zip_entries_import_with_exact_names_and_contents() {
        use zip::CompressionMethod;
        let out_dir = tempfile::tempdir().unwrap();
        let dst_profiles = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        let zip_path = out_dir.path().join("legacy.zip");

        // Build with ASCII placeholders of identical byte length, then patch raw UTF-8 bytes
        // in both local and central headers -> flag_bits stays 0, like macOS Info-ZIP `zip`.
        let mut buf = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            writer.start_file("profiles/xxxxxxxxx.conf", opts).unwrap();
            writer.write_all(b"FIRST_XFX").unwrap();
            writer.start_file("profiles/yyyyyyyyy.conf", opts).unwrap();
            writer.write_all(b"SECOND_CAT").unwrap();
            writer
                .start_file(
                    "manifest.json",
                    opts.compression_method(CompressionMethod::Stored),
                )
                .unwrap();
            writer
                .write_all(
                    r#"{"active_profile":"AI - DNS Proxy","files":[{"file_name":"小飞象.conf","size_bytes":9}]}"#
                        .as_bytes(),
                )
                .unwrap();
            writer.finish().unwrap();
        }

        for (placeholder, utf8_name) in [
            (
                b"profiles/xxxxxxxxx.conf".as_slice(),
                "profiles/小飞象.conf".as_bytes(),
            ),
            (
                b"profiles/yyyyyyyyy.conf".as_slice(),
                "profiles/订阅猫.conf".as_bytes(),
            ),
        ] {
            assert_eq!(placeholder.len(), utf8_name.len());
            let mut patched = Vec::new();
            let mut rest = &buf[..];
            while let Some(pos) = rest
                .windows(placeholder.len())
                .position(|w| w == placeholder)
            {
                patched.extend_from_slice(&rest[..pos]);
                patched.extend_from_slice(utf8_name);
                rest = &rest[pos + placeholder.len()..];
            }
            patched.extend_from_slice(rest);
            buf = patched;
        }

        fs::write(&zip_path, &buf).unwrap();

        let plan = inspect_import_bundle_against_dir(&zip_path, dst_profiles.path()).unwrap();
        assert_eq!(plan.active_profile, "AI - DNS Proxy");
        let xfx = plan
            .items
            .iter()
            .find(|i| i.file_name == "小飞象.conf")
            .expect("should find 小飞象.conf");
        assert_eq!(xfx.size_bytes, 9);
        assert!(plan.items.iter().any(|i| i.file_name == "订阅猫.conf"));

        let selected = vec!["小飞象.conf".to_string(), "订阅猫.conf".to_string()];
        import_bundle_into_dir(
            &zip_path,
            dst_profiles.path(),
            backups.path(),
            &selected,
            false,
        )
        .unwrap();

        assert_eq!(
            fs::read_to_string(dst_profiles.path().join("小飞象.conf")).unwrap(),
            "FIRST_XFX"
        );
        assert_eq!(
            fs::read_to_string(dst_profiles.path().join("订阅猫.conf")).unwrap(),
            "SECOND_CAT"
        );
        assert!(!dst_profiles.path().join("?????????.conf").exists());
    }

    #[cfg(unix)]
    #[test]
    fn wildcard_characters_in_filenames_are_matched_literally() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let dst_profiles = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();

        fs::write(src.path().join("a*b.conf"), "ONLY_STAR").unwrap();
        fs::write(src.path().join("axxb.conf"), "PLAIN_X").unwrap();

        let zip_path = out_dir.path().join("wild.zip");
        export_bundle_from_dir(src.path(), &zip_path, "", &ExportOptions::default()).unwrap();

        import_bundle_into_dir(
            &zip_path,
            dst_profiles.path(),
            backups.path(),
            &["a*b.conf".to_string(), "axxb.conf".to_string()],
            false,
        )
        .unwrap();

        assert_eq!(
            fs::read_to_string(dst_profiles.path().join("a*b.conf")).unwrap(),
            "ONLY_STAR"
        );
        assert_eq!(
            fs::read_to_string(dst_profiles.path().join("axxb.conf")).unwrap(),
            "PLAIN_X"
        );
    }

    #[test]
    fn import_rejects_traversal_paths_and_sanitizes_manifest_profile() {
        let out_dir = tempfile::tempdir().unwrap();
        let dst_profiles = tempfile::tempdir().unwrap();
        let zip_path = out_dir.path().join("evil.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("../evil.conf", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"bad").unwrap();
            writer.finish().unwrap();
        }
        assert!(inspect_import_bundle_against_dir(&zip_path, dst_profiles.path()).is_err());

        assert_eq!(sanitize_active_profile_name("../../evil"), None);
        assert_eq!(sanitize_active_profile_name("a/b"), None);
        assert_eq!(sanitize_active_profile_name(""), None);
        assert_eq!(
            sanitize_active_profile_name("AI - DNS Proxy.conf"),
            Some("AI - DNS Proxy".to_string())
        );
    }

    #[test]
    fn policy_group_selections_and_mode_roundtrip_in_manifest() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let dst_profiles = tempfile::tempdir().unwrap();

        fs::write(
            src.path().join("AI - DNS Proxy.conf"),
            "[General]\n[Rule]\nFINAL,DIRECT\n",
        )
        .unwrap();

        let groups = vec![
            PolicyGroup {
                id: "Proxy".to_string(),
                label: "Proxy".to_string(),
                kind: "手动选择策略组".to_string(),
                selected_node: "🇭🇰 香港 01丨1x HK".to_string(),
                options: vec![],
            },
            PolicyGroup {
                id: "AI".to_string(),
                label: "AI".to_string(),
                kind: "手动选择策略组".to_string(),
                selected_node: "🇺🇸 美国-纽约 01丨1x US".to_string(),
                options: vec![],
            },
            PolicyGroup {
                id: "DNS Relay".to_string(),
                label: "DNS Relay".to_string(),
                kind: "Fallback 策略组".to_string(),
                selected_node: "DNS Relay US".to_string(),
                options: vec![],
            },
        ];
        let selections = collect_manual_group_selections(groups);
        assert_eq!(selections.len(), 2, "fallback group must not be exported");
        assert_eq!(
            selections.get("AI").map(String::as_str),
            Some("🇺🇸 美国-纽约 01丨1x US")
        );

        let zip_path = out_dir.path().join("with-selections.zip");
        export_bundle_from_dir_with_runtime(
            src.path(),
            &zip_path,
            "AI - DNS Proxy",
            &ExportOptions::default(),
            selections,
            Some("rule".to_string()),
        )
        .unwrap();

        let plan = inspect_import_bundle_against_dir(&zip_path, dst_profiles.path()).unwrap();
        assert_eq!(
            plan.outbound_mode.as_deref(),
            Some("rule"),
            "outbound_mode parsed from manifest"
        );
        assert_eq!(
            plan.policy_group_selections
                .get("Proxy")
                .map(String::as_str),
            Some("🇭🇰 香港 01丨1x HK")
        );
        assert!(!plan.policy_group_selections.contains_key("DNS Relay"));

        assert_eq!(
            parse_outbound_mode("Mode: rule\n"),
            Some("rule".to_string())
        );
        assert_eq!(
            parse_outbound_mode("Mode: proxy"),
            Some("proxy".to_string())
        );
        assert_eq!(parse_outbound_mode("Mode: bogus"), None);
        assert_eq!(parse_outbound_mode(""), None);
    }

    #[test]
    fn deferred_remote_includes_are_marked_and_restorable() {
        let input = "[Proxy]\nDNS Relay = ss, 1.1.1.1, 443\n#!include https://sub.example.com/a?token=1\n#!include local-nodes.conf\n\n[Host]\n#!include SurgePilot-Host.dconf\n#!include https://sub.example.com/hosts\n\n[Rule]\n#!include SurgePilot.dconf\n";
        let (deferred, urls) = defer_remote_includes(input);
        assert_eq!(
            urls,
            vec![
                "https://sub.example.com/a?token=1",
                "https://sub.example.com/hosts"
            ]
        );
        // Local includes must remain active; deferred lines must be plain `#` comments.
        assert!(deferred.contains("\n#!include local-nodes.conf\n"));
        assert!(deferred.contains("\n#!include SurgePilot.dconf\n"));
        assert!(
            !deferred
                .lines()
                .any(|l| l.starts_with("#!include https://"))
        );

        let items = parse_deferred_lines("Main.conf", &deferred);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].original_url, "https://sub.example.com/a?token=1");

        // Restore first original URL
        let restored =
            deferred_line_replaced(&deferred, items[0].line_index, &items[0].original_url, None)
                .unwrap();
        assert!(restored.contains("\n#!include https://sub.example.com/a?token=1\n"));
        assert_eq!(parse_deferred_lines("Main.conf", &restored).len(), 1);

        // Replace second URL with new one
        let next = deferred_line_replaced(
            &restored,
            items[1].line_index,
            &items[1].original_url,
            Some("https://new.example.com/sub?token=abc"),
        )
        .unwrap();
        assert!(next.contains("\n#!include https://new.example.com/sub?token=abc\n"));
        assert_eq!(parse_deferred_lines("Main.conf", &next).len(), 0);

        // Reject invalid URL and stale line index/url
        assert!(deferred_line_replaced(input, 0, "https://x", Some("not-a-url")).is_err());
        assert!(
            deferred_line_replaced(&deferred, items[0].line_index, "https://wrong", None).is_err()
        );
        assert!(deferred_line_replaced(&deferred, 9999, &items[0].original_url, None).is_err());
    }

    #[test]
    fn export_and_import_preserve_utf8_filenames() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let dst_profiles = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        let cjk_name = "小飞象.conf";
        fs::write(
            src.path().join(cjk_name),
            "[General]\nskip-proxy = 127.0.0.1\n",
        )
        .unwrap();

        let zip_path = out_dir.path().join("utf8.zip");
        let summary =
            export_bundle_from_dir(src.path(), &zip_path, "小飞象", &ExportOptions::default())
                .unwrap();
        assert_eq!(summary.file_count, 1);

        // Verify the central directory header marks UTF-8 (general purpose bit 11 = 0x0800)
        let raw = fs::read(&zip_path).unwrap();
        let needle = format!("profiles/{cjk_name}").into_bytes();
        let entry_pos = raw
            .windows(4)
            .enumerate()
            .find_map(|(i, w)| {
                if w == [0x50, 0x4b, 0x01, 0x02] && i + 46 + needle.len() <= raw.len() {
                    let name_len = u16::from_le_bytes([raw[i + 28], raw[i + 29]]) as usize;
                    if name_len == needle.len()
                        && &raw[i + 46..i + 46 + name_len] == needle.as_slice()
                    {
                        return Some(i);
                    }
                }
                None
            })
            .expect("UTF-8 filename should exist in zip central directory");
        let flags = u16::from_le_bytes([raw[entry_pos + 8], raw[entry_pos + 9]]);
        assert_ne!(flags & 0x0800, 0, "zip UTF-8 flag bit 11 must be set");

        // Inspect & import back
        let plan = inspect_import_bundle_against_dir(&zip_path, dst_profiles.path()).unwrap();
        let names: Vec<&str> = plan.items.iter().map(|i| i.file_name.as_str()).collect();
        assert_eq!(names, vec![cjk_name]);

        import_bundle_into_dir(
            &zip_path,
            dst_profiles.path(),
            backups.path(),
            &[cjk_name.to_string()],
            false,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(dst_profiles.path().join(cjk_name)).unwrap(),
            "[General]\nskip-proxy = 127.0.0.1\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn import_reads_legacy_zip_with_utf8_filename_without_flag() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let dst_profiles = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        let cjk_name = "小飞象.conf";
        fs::create_dir_all(src.path().join("profiles")).unwrap();
        fs::write(src.path().join("profiles").join(cjk_name), "legacy-utf8").unwrap();

        let legacy_zip = out_dir.path().join("legacy.zip");
        let status = Command::new("zip")
            .current_dir(src.path())
            .args(["-rq"])
            .arg(&legacy_zip)
            .arg(".")
            .status()
            .unwrap();
        assert!(status.success());

        let plan = inspect_import_bundle_against_dir(&legacy_zip, dst_profiles.path()).unwrap();
        let names: Vec<&str> = plan.items.iter().map(|i| i.file_name.as_str()).collect();
        assert_eq!(names, vec![cjk_name]);

        import_bundle_into_dir(
            &legacy_zip,
            dst_profiles.path(),
            backups.path(),
            &[cjk_name.to_string()],
            false,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(dst_profiles.path().join(cjk_name)).unwrap(),
            "legacy-utf8"
        );
    }

    #[test]
    fn mihomo_export_and_redaction_and_roundtrip_zip_import() {
        let cfg_dir = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let dst_dir = tempfile::tempdir().unwrap();

        fs::create_dir_all(cfg_dir.path().join("providers")).unwrap();
        let yaml = r#"mixed-port: 7890
mode: rule
secret: "top-api-secret"
proxies:
  - name: "Home HK"
    type: vless
    server: 198.51.100.10
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    password: my-raw-password
proxy-providers:
  SubA:
    type: http
    url: https://airport.example.com/api/v1/subscribe?token=secret999
    path: ./providers/sub-a.yaml
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - Home HK
      - DIRECT
rules:
  - MATCH,Proxy
"#;
        let local_provider = "proxies:\n  - { name: P1, type: ss, server: 203.0.113.2, port: 8388, password: prov-secret }\n";
        fs::write(cfg_dir.path().join("config.yaml"), yaml).unwrap();
        fs::write(cfg_dir.path().join("providers").join("local.yaml"), local_provider).unwrap();
        // Non-config files (binaries / logs) must not be packed.
        fs::write(cfg_dir.path().join("geoip.metadb"), b"\x00\x01\x02").unwrap();

        let plan = build_mihomo_export_plan_in_dir(cfg_dir.path(), "config");
        let names: Vec<&str> = plan.items.iter().map(|i| i.file_name.as_str()).collect();
        assert_eq!(names, vec!["config.yaml", "providers/local.yaml"]);
        assert_eq!(plan.subscription_count, 1);

        // 1. Unredacted export -> round-trip into mihomo zip importer
        let raw_zip = out_dir.path().join("mihomo-raw.zip");
        let mut sels = BTreeMap::new();
        sels.insert("Proxy".to_string(), "Home HK".to_string());
        let summary = export_mihomo_bundle_from_dir(
            cfg_dir.path(),
            &raw_zip,
            "config",
            &ExportOptions::default(),
            sels,
            Some("global".to_string()),
        )
        .unwrap();
        assert_eq!(summary.file_count, 2);
        assert!(!summary.redacted);

        let target_yaml = dst_dir.path().join("config.yaml");
        let imported = super::super::mihomo::import::inspect_mihomo_import_for(
            &raw_zip,
            &target_yaml,
            dst_dir.path(),
            None,
        )
        .unwrap();
        assert_eq!(imported.profile_name, "config");
        assert!(imported.yaml_text.contains("mode: global"));
        assert!(imported.yaml_text.contains("my-raw-password"));
        assert_eq!(imported.policy_group_selections.get("Proxy").map(String::as_str), Some("Home HK"));
        assert_eq!(imported.provider_files.len(), 1);
        assert_eq!(imported.provider_files[0].0, "providers/local.yaml");

        // 2. Redacted export -> masks YAML password/uuid/secret/URL and is rejected for import
        let redacted_zip = out_dir.path().join("mihomo-redacted.zip");
        export_mihomo_bundle_from_dir(
            cfg_dir.path(),
            &redacted_zip,
            "config",
            &ExportOptions {
                redact_secrets: true,
                ..ExportOptions::default()
            },
            BTreeMap::new(),
            None,
        )
        .unwrap();
        let mut archive = open_zip_archive(&redacted_zip).unwrap();
        let cfg_text = String::from_utf8(read_zip_entry_exact(&mut archive, "profiles/config.yaml").unwrap()).unwrap();
        let prov_text = String::from_utf8(read_zip_entry_exact(&mut archive, "profiles/providers/local.yaml").unwrap()).unwrap();
        assert!(!cfg_text.contains("top-api-secret"), "secret leaked: {cfg_text}");
        assert!(!cfg_text.contains("11111111"), "uuid leaked: {cfg_text}");
        assert!(!cfg_text.contains("my-raw-password"), "password leaked: {cfg_text}");
        assert!(!cfg_text.contains("secret999"), "subscription token leaked: {cfg_text}");
        assert!(!prov_text.contains("prov-secret"), "provider inline password leaked: {prov_text}");

        assert!(
            super::super::mihomo::import::inspect_mihomo_import_for(
                &redacted_zip,
                &target_yaml,
                dst_dir.path(),
                None,
            )
            .is_err()
        );
    }
}
