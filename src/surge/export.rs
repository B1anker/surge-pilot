use super::backups::{
    atomic_write, create_backup_from_dir, managed_backups_dir, rollback_files, surge_profiles_dir,
};
use super::draft::mask_config;
use super::resources::{format_unix_local, now_unix_secs};
use super::{SURGE_CLI_PATH, has_surge_cli};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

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

pub fn build_export_plan(active_profile_name: &str) -> ExportPlan {
    let dir = surge_profiles_dir();
    build_export_plan_in_dir(&dir, active_profile_name)
}

pub(crate) fn build_export_plan_in_dir(profiles_dir: &Path, active_profile_name: &str) -> ExportPlan {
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

    if manifest.redacted {
        lines.push("## 重要提示".to_string());
        lines.push(String::new());
        lines.push(
            "此导出包已对私有链接路径、查询参数与节点凭据进行打码处理，**请勿直接覆盖到 Surge Profiles 目录**。"
                .to_string(),
        );
    } else {
        lines.push("## 在另一台 Mac 上恢复".to_string());
        lines.push(String::new());
        lines.push(
            "1. 将 `profiles/` 目录中的文件复制到新电脑的 `~/Library/Application Support/Surge/Profiles/`。"
                .to_string(),
        );
        lines.push(
            "2. 在 Surge 中确认主配置及本地模块 `SurgePilot.sgmodule` 已启用，并执行重载。"
                .to_string(),
        );
        lines.push(
            "3. 打开 Surge Pilot，确认规则、DNS/Host 与外部订阅正常加载。"
                .to_string(),
        );
        lines.push(
            "4. 此包包含私有订阅链接和节点凭据，请妥善保管，不要公开分享。".to_string(),
        );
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
            lines.push(format!("- `[{}]` `{}` ({})", s.kind, s.value, s.source_file));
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
    let profiles_dir = surge_profiles_dir();
    export_bundle_from_dir(&profiles_dir, dest_zip, active_profile_name, opts)
}

pub(crate) fn export_bundle_from_dir(
    profiles_dir: &Path,
    dest_zip: &Path,
    active_profile_name: &str,
    opts: &ExportOptions,
) -> Result<ExportSummary, String> {
    if !opts.include_surgepilot && !opts.include_surge_profiles {
        return Err("请至少选择一类要导出的配置".to_string());
    }
    if !profiles_dir.is_dir() {
        return Err(format!("未找到 Surge Profiles 目录：{}", profiles_dir.display()));
    }

    let plan = build_export_plan_in_dir(profiles_dir, active_profile_name);
    let selected = plan.filtered(opts);
    if selected.is_empty() {
        return Err("当前选项下没有可导出的配置文件".to_string());
    }

    let staging =
        tempfile::tempdir().map_err(|e| format!("创建临时导出目录失败: {e}"))?;
    let staged_profiles = staging.path().join("profiles");
    fs::create_dir_all(&staged_profiles)
        .map_err(|e| format!("创建 profiles 暂存目录失败: {e}"))?;

    let mut manifest_files = Vec::new();
    let mut subscriptions = Vec::new();
    let mut total_size_bytes = 0u64;

    for item in selected {
        let raw_bytes = fs::read(&item.source_path)
            .map_err(|e| format!("读取 {} 失败: {e}", item.file_name))?;
        let text = String::from_utf8_lossy(&raw_bytes);

        for mut sub in extract_subscriptions(&item.file_name, &text) {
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

        let dst_file = staged_profiles.join(&item.file_name);
        fs::write(&dst_file, &out_bytes)
            .map_err(|e| format!("写入暂存文件 {} 失败: {e}", item.file_name))?;

        let size = out_bytes.len() as u64;
        total_size_bytes = total_size_bytes.saturating_add(size);
        manifest_files.push(ManifestFile {
            path: format!("profiles/{}", item.file_name),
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
    };

    let manifest_json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("生成 manifest.json 失败: {e}"))?;
    fs::write(staging.path().join("manifest.json"), manifest_json)
        .map_err(|e| format!("写入 manifest.json 失败: {e}"))?;

    let readme = build_restore_readme(&manifest);
    fs::write(staging.path().join("RESTORE.md"), readme)
        .map_err(|e| format!("写入 RESTORE.md 失败: {e}"))?;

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
    let temp_zip_name = format!(
        ".surge-pilot-export-{}-{}.tmp.zip",
        std::process::id(),
        ts
    );
    let temp_zip = parent.join(temp_zip_name);
    if temp_zip.exists() {
        let _ = fs::remove_file(&temp_zip);
    }

    let mut top_entries = vec!["RESTORE.md", "manifest.json", "profiles"];
    top_entries.sort_unstable();
    let status = Command::new("bsdtar")
        .args(["--no-xattrs", "--format=zip", "--options=zip:hdrcharset=UTF-8", "-cf"])
        .arg(&temp_zip)
        .arg("-C")
        .arg(staging.path())
        .args(&top_entries)
        .status()
        .map_err(|e| format!("调用 bsdtar 打包失败: {e}"))?;

    if !status.success() {
        let _ = fs::remove_file(&temp_zip);
        return Err(format!("zip 打包失败（退出码：{:?}）", status.code()));
    }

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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportSummary {
    pub restored_files: Vec<String>,
    pub safety_backup_name: String,
    pub reloaded_surge: bool,
    pub switched_profile: Option<String>,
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

fn list_zip_entries(zip_path: &Path) -> Result<Vec<String>, String> {
    if !zip_path.is_file() {
        return Err(format!("未找到导出包文件：{}", zip_path.display()));
    }
    let out = Command::new("bsdtar")
        .args(["--options=hdrcharset=UTF-8", "-tf"])
        .arg(zip_path)
        .output()
        .map_err(|e| format!("调用 bsdtar 读取压缩包失败: {e}"))?;
    if !out.status.success() {
        return Err("无法读取 .zip 文件，请确认是有效的 Surge Pilot 导出包".to_string());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

fn read_zip_entry(zip_path: &Path, entry: &str) -> Result<Vec<u8>, String> {
    let out = Command::new("bsdtar")
        .args(["--options=hdrcharset=UTF-8", "-xOf"])
        .arg(zip_path)
        .arg(entry)
        .output()
        .map_err(|e| format!("调用 bsdtar 读取 {entry} 失败: {e}"))?;
    if !out.status.success() {
        return Err(format!("读取压缩包内 {entry} 失败"));
    }
    Ok(out.stdout)
}

pub fn inspect_import_bundle(zip_path: &Path) -> Result<ImportPlan, String> {
    let profiles_dir = surge_profiles_dir();
    inspect_import_bundle_against_dir(zip_path, &profiles_dir)
}

pub(crate) fn inspect_import_bundle_against_dir(
    zip_path: &Path,
    profiles_dir: &Path,
) -> Result<ImportPlan, String> {
    let entries = list_zip_entries(zip_path)?;
    for e in &entries {
        if e.starts_with('/') || e.split('/').any(|seg| seg == "..") {
            return Err("压缩包内包含不安全路径，已拒绝导入".to_string());
        }
    }

    let has_manifest = entries.iter().any(|e| e == "manifest.json");
    let manifest = if has_manifest {
        let bytes = read_zip_entry(zip_path, "manifest.json")?;
        let parsed: ImportManifest = serde_json::from_slice(&bytes)
            .map_err(|e| format!("manifest.json 解析失败: {e}"))?;
        Some(parsed)
    } else {
        None
    };

    let active_profile = manifest
        .as_ref()
        .map(|m| m.active_profile.clone())
        .unwrap_or_default();
    let mut items = Vec::new();

    for entry in &entries {
        let Some(name) = entry.strip_prefix("profiles/") else {
            continue;
        };
        if !is_safe_profile_filename(name) {
            continue;
        }
        let size_bytes = manifest
            .as_ref()
            .and_then(|m| m.files.iter().find(|f| f.file_name == name))
            .map(|f| f.size_bytes)
            .unwrap_or(0);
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
        return Err("导出包中没有可导入的 Surge 配置文件（profiles/*.conf|.dconf|.sgmodule|.list）".to_string());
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

    fs::create_dir_all(profiles_dir)
        .map_err(|e| format!("创建 Surge Profiles 目录失败: {e}"))?;

    // Extract archive into a temp dir after validating zip safety so UTF-8 and glob chars stay intact
    let extract_dir = tempfile::tempdir().map_err(|e| format!("创建临时解压目录失败: {e}"))?;
    let extract_out = Command::new("bsdtar")
        .args(["--no-same-owner", "--options=hdrcharset=UTF-8", "-xf"])
        .arg(zip_path)
        .arg("-C")
        .arg(extract_dir.path())
        .output()
        .map_err(|e| format!("调用 bsdtar 解压压缩包失败: {e}"))?;
    if !extract_out.status.success() {
        let msg = String::from_utf8_lossy(&extract_out.stderr);
        return Err(format!("解压导出包失败：{}", msg.trim()));
    }

    let mut payloads: Vec<(PathBuf, String, Vec<u8>)> = Vec::with_capacity(targets.len());
    for item in &targets {
        let extracted = extract_dir.path().join(&item.rel_path);
        let meta = fs::symlink_metadata(&extracted)
            .map_err(|_| format!("导出包中未找到文件：{}", item.file_name))?;
        if !meta.file_type().is_file() {
            return Err(format!("导出包内条目类型不安全：{}", item.file_name));
        }
        let bytes =
            fs::read(&extracted).map_err(|e| format!("读取解压文件 {} 失败: {e}", item.file_name))?;
        payloads.push((
            profiles_dir.join(&item.file_name),
            item.file_name.clone(),
            bytes,
        ));
    }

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
    let mut switched_profile = None;
    if reload_surge {
        let target_profile = plan
            .active_profile
            .trim()
            .strip_suffix(".conf")
            .unwrap_or(plan.active_profile.trim());
        let target_conf = format!("{target_profile}.conf");
        let should_switch = !target_profile.is_empty()
            && restored_files.iter().any(|f| f == &target_conf)
            && super::get_live_active_profile_name().as_deref() != Some(target_profile);

        if should_switch {
            let switch_out = Command::new(SURGE_CLI_PATH)
                .args(["profile", "switch", target_profile])
                .output();
            if let Ok(out) = switch_out
                && out.status.success()
            {
                reloaded_surge = true;
                switched_profile = Some(target_profile.to_string());
            }
        }

        if !reloaded_surge {
            let out = Command::new(SURGE_CLI_PATH)
                .arg("reload")
                .output()
                .map_err(|e| {
                    rollback_files(&originals);
                    format!("调用 surge-cli 重载失败，已尝试回滚：{e}")
                })?;
            if !out.status.success() {
                rollback_files(&originals);
                let msg = String::from_utf8_lossy(&out.stderr);
                return Err(format!(
                    "Surge 重载失败，已回滚原配置：{}",
                    msg.trim()
                ));
            }
            reloaded_surge = true;
        }
    }

    Ok(ImportSummary {
        restored_files,
        safety_backup_name,
        reloaded_surge,
        switched_profile,
    })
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
        let out = Command::new("unzip")
            .args(["-p", zip_path.to_str().unwrap(), entry])
            .output()
            .expect("unzip should work");
        assert!(out.status.success(), "unzip failed for {entry}");
        String::from_utf8(out.stdout).unwrap()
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
        let mode = fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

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
        assert_eq!(summary.output_path, out_dir.path().join("redacted-export.zip"));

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
            !plan.items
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
    }

    #[test]
    fn export_and_import_preserve_utf8_filenames() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let dst_profiles = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        let cjk_name = "小飞象.conf";
        fs::write(src.path().join(cjk_name), "[General]\nskip-proxy = 127.0.0.1\n").unwrap();

        let zip_path = out_dir.path().join("utf8.zip");
        let summary = export_bundle_from_dir(
            src.path(),
            &zip_path,
            "小飞象",
            &ExportOptions::default(),
        )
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
                    if name_len == needle.len() && &raw[i + 46..i + 46 + name_len] == needle.as_slice() {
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
}
