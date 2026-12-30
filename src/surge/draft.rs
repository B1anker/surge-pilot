use super::*;
mod publish;
const OFF: &str = "# surge-pilot-disabled: ";
const HOST_FILE: &str = "SurgePilot-Host.dconf";
const SECRET_KEYS: &[&str] = &[
    "auth-str",
    "obfs-password",
    "password",
    "passwd",
    "private-key",
    "psk",
    "secret",
    "token",
    "uuid",
];
use std::io::{self, Write};

#[derive(Clone, Debug)]
pub(super) struct Draft {
    path: PathBuf,
    previous: Option<Vec<u8>>,
    template: Vec<Slot>,
    mihomo_template: Option<mihomo::yaml::MihomoRuleTemplate>,
    parent_profile: Option<(PathBuf, Vec<u8>)>,
    sources: Vec<(PathBuf, Option<Vec<u8>>)>,
}
#[derive(Clone, Debug)]
enum Slot {
    Boundary,
    Fixed(String),
    Editable(u64),
    Insert,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct State {
    baseline: Vec<OverrideRule>,
    rules: Vec<OverrideRule>,
}

fn optional(p: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        other => other.map(Some),
    }
}
fn section(text: &str) -> io::Result<&str> {
    let mut lines = text.split_inclusive('\n');
    if !lines.any(|s| s.trim().eq_ignore_ascii_case("[Rule]")) {
        return Err(io::Error::other("找不到 [Rule]"));
    }
    let body = &text[text.len() - lines.clone().map(str::len).sum::<usize>()..];
    Ok(body.split("\n[").next().unwrap())
}
impl Draft {
    fn open(name: &str, profiles: &Path, root: &Path) -> io::Result<(Self, State)> {
        if name.contains('/') || name.is_empty() {
            return Err(io::Error::other("配置名无效"));
        }
        let profile = profiles.join(format!("{name}.conf"));
        let module = profiles.join("SurgePilot.sgmodule");
        let raw = fs::read(&profile)?;
        let original = section(std::str::from_utf8(&raw).map_err(io::Error::other)?)?;
        let (profile, raw, parent_profile) = if original.trim() == "#!include SurgePilot.dconf" {
            let file = profiles.join("SurgePilot.dconf");
            if !fs::symlink_metadata(&file)?.is_file() {
                return Err(io::Error::other("规则文件必须是本地普通文件"));
            }
            let data = fs::read(&file)?;
            (file, data, Some((profile, raw)))
        } else {
            if original
                .lines()
                .any(|l| l.trim_start().starts_with("#!include"))
            {
                return Err(io::Error::other("未识别的规则引用，已停止编辑"));
            }
            (profile, raw, None)
        };
        let overlay = optional(&module)?;
        let mut baseline = Vec::new();
        let mut template = Vec::new();
        let mut insertion = None;
        for (is_module, source) in [(true, overlay.as_deref()), (false, Some(raw.as_slice()))] {
            if !is_module {
                template.push(Slot::Boundary);
            }
            let Some(bytes) = source else { continue };
            let body = section(std::str::from_utf8(bytes).map_err(io::Error::other)?)?;
            for line in body.lines() {
                let enabled = !line.starts_with(OFF);
                let line = line.strip_prefix(OFF).unwrap_or(line);
                let keyword = line.split(',').next().unwrap_or("").trim();
                if RuleType::from_surge_keyword(keyword).is_some() {
                    let mut rule = parse_sgmodule_rules(&format!("[Rule]\n{line}"))
                        .pop()
                        .ok_or_else(|| io::Error::other("规则格式错误"))?;
                    rule.enabled = enabled;
                    rule.id = baseline.len() as u64 + 1;
                    template.push(Slot::Editable(rule.id));
                    baseline.push(rule);
                } else {
                    if !is_module
                        && (keyword == "DEST-PORT" || line.trim().starts_with("RULE-SET,LAN,"))
                    {
                        insertion = Some(template.len() + 1)
                    }
                    if !is_module
                        && matches!(keyword, "FINAL" | "RULE-SET" | "GEOIP" | "IN-PORT")
                        && insertion.is_none()
                    {
                        insertion = Some(template.len())
                    }
                    template.push(Slot::Fixed(line.into()));
                }
            }
        }
        template.insert(insertion.unwrap_or(template.len()), Slot::Insert);
        let path = root.join(format!("{name}.draft.json"));
        let previous = optional(&path)?;
        let state = if let Some(bytes) = &previous {
            let state: State = serde_json::from_slice(bytes)?;
            if state.baseline != baseline {
                return Err(io::Error::other("原配置已变化，请先合并草稿"));
            }
            state
        } else {
            State {
                rules: baseline.clone(),
                baseline,
            }
        };
        Ok((
            Self {
                path,
                previous,
                template,
                mihomo_template: None,
                parent_profile,
                sources: vec![(profile, Some(raw)), (module, overlay)],
            },
            state,
        ))
    }

    fn open_mihomo(config_path: &Path, root: &Path) -> io::Result<(Self, State)> {
        if !config_path.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "未找到 mihomo 配置文件 ({})，请先放入 config.yaml 或设置 MIHOMO_CONFIG_DIR",
                    config_path.display()
                ),
            ));
        }
        let raw = fs::read(config_path)?;
        let text = std::str::from_utf8(&raw).map_err(io::Error::other)?;
        let tpl = mihomo::yaml::parse_mihomo_rules_template(text);
        let baseline = tpl.baseline.clone();
        let name = config_path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("config");
        let path = root.join(format!("{name}.draft.json"));
        let previous = optional(&path)?;
        let state = if let Some(bytes) = &previous {
            let state: State = serde_json::from_slice(bytes)?;
            if state.baseline != baseline {
                return Err(io::Error::other("原 YAML 配置已变化，请先合并或清理草稿"));
            }
            state
        } else {
            State {
                rules: baseline.clone(),
                baseline,
            }
        };
        Ok((
            Self {
                path,
                previous,
                template: Vec::new(),
                mihomo_template: Some(tpl),
                parent_profile: None,
                sources: vec![(config_path.to_path_buf(), Some(raw))],
            },
            state,
        ))
    }

    fn is_mihomo(&self) -> bool {
        self.mihomo_template.is_some()
    }

    fn check_parent(&self) -> io::Result<()> {
        if let Some((p, b)) = &self.parent_profile {
            if fs::read(p)? != *b {
                return Err(io::Error::other("主配置已变化，请重新打开"));
            }
        }
        Ok(())
    }
    fn root_profile(&self) -> &Path {
        self.parent_profile
            .as_ref()
            .map(|(p, _)| p)
            .unwrap_or(&self.sources[0].0)
    }
    fn main_profile(&self) -> Option<(&Path, &[u8])> {
        if let Some((path, bytes)) = &self.parent_profile {
            return Some((path.as_path(), bytes.as_slice()));
        }
        let (path, bytes) = self.sources.first()?;
        Some((path.as_path(), bytes.as_deref()?))
    }
    fn store(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        let dir = self.path.parent().unwrap();
        crate::platform::create_private_dir(dir, true)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(".lock"))?;
        lock.try_lock().map_err(io::Error::other)?;
        if optional(&self.path)? != self.previous {
            return Err(io::Error::other("草稿已被其他窗口修改，请重新打开"));
        }
        self.check_parent()?;
        for (path, expected) in &self.sources {
            if optional(path)? != *expected {
                return Err(io::Error::other("来源已更新，请重新打开"));
            }
        }
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.path).map_err(|e| e.error)?;
        self.previous = Some(bytes);
        Ok(())
    }
}

impl SurgeWorkspace {
    pub(super) fn from_mihomo_config(
        settings: &mihomo::MihomoSettings,
        groups: Vec<PolicyGroup>,
        root: &Path,
        api_live: bool,
    ) -> Self {
        let config_path = settings.config_path();
        let name = settings.profile_name();
        let (draft, error, state) = match Draft::open_mihomo(&config_path, root) {
            Ok((d, s)) => (Some(d), None, s),
            Err(e) => (
                None,
                Some(format!("只读 · {e}")),
                State {
                    rules: vec![],
                    baseline: vec![],
                },
            ),
        };
        let next_id = state
            .rules
            .iter()
            .chain(&state.baseline)
            .map(|r| r.id)
            .max()
            .unwrap_or(0)
            + 1;
        let has_draft_json = root.join(format!("{name}.draft.json")).exists();
        let is_draft_mode = !(error.is_none() && api_live && !has_draft_json);
        Self {
            active_profile_name: name,
            is_draft_mode,
            draft,
            error,
            groups,
            baseline_rules: state.baseline,
            rules: state.rules,
            next_id,
            history: vec![],
        }
    }

    pub(super) fn from_profile(
        name: String,
        groups: Vec<PolicyGroup>,
        profiles: &Path,
        root: &Path,
    ) -> Self {
        let (draft, error, state) = match Draft::open(&name, profiles, root) {
            Ok((d, s)) => (Some(d), None, s),
            Err(e) => (
                None,
                Some(format!("只读 · {e}")),
                State {
                    rules: vec![],
                    baseline: vec![],
                },
            ),
        };
        let next_id = state
            .rules
            .iter()
            .chain(&state.baseline)
            .map(|r| r.id)
            .max()
            .unwrap_or(0)
            + 1;
        Self {
            active_profile_name: name,
            is_draft_mode: true,
            draft,
            error,
            groups,
            baseline_rules: state.baseline,
            rules: state.rules,
            next_id,
            history: vec![],
        }
    }
    pub fn detached(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|d| d.parent_profile.is_some())
    }
    pub fn save_draft_only(&mut self) -> Result<(), String> {
        let d = self
            .draft
            .as_mut()
            .ok_or_else(|| self.error.clone().unwrap_or_default())?;
        for r in &self.rules {
            if r.group.is_empty()
                || r.group.contains([',', '#', '\n', '\r'])
                || r.value.contains(['\n', '\r'])
                || r.note.contains(['\n', '\r'])
            {
                return Err("无效规则".into());
            }
        }
        let bytes = serde_json::to_vec_pretty(&State {
            baseline: self.baseline_rules.clone(),
            rules: self.rules.clone(),
        })
        .map_err(|e| e.to_string())?;
        d.store(bytes).map_err(|e| e.to_string())
    }
    pub fn render_rules(&self, redact: bool) -> String {
        if let Some(d) = &self.draft {
            if let Some(tpl) = &d.mihomo_template {
                let mut lines = vec!["rules:".to_string()];
                lines.extend(mihomo::yaml::render_mihomo_rules_body(
                    tpl,
                    self.baseline_rules.len(),
                    &self.rules,
                    redact,
                    false,
                ));
                return lines.join("\n") + "\n";
            }
        }
        self.render_sections(redact, false)
    }
    fn render_sections(&self, redact: bool, live: bool) -> String {
        let Some(d) = &self.draft else {
            return String::new();
        };
        let mut lines = vec!["[Rule]".to_string()];
        let mut pending = self.rules.iter().peekable();
        let base = self.baseline_rules.len() as u64;
        for slot in &d.template {
            let until = match slot {
                Slot::Boundary => {
                    if live {
                        lines.push("\0".into())
                    }
                    continue;
                }
                Slot::Fixed(s) => {
                    lines.push(if redact && s.contains("://") {
                        "# 外部规则源已隐藏".into()
                    } else {
                        s.clone()
                    });
                    continue;
                }
                Slot::Editable(id) => *id,
                Slot::Insert => 0,
            };
            // Original IDs are ordered; newly inserted rules precede their next
            // original neighbour, or the explicit insertion slot.
            if until != 0 && !self.rules.iter().any(|r| r.id == until) {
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
                let value =
                    if r.rule_type.is_app() && r.value.contains(' ') && !r.value.starts_with('"') {
                        format!("\"{}\"", r.value)
                    } else {
                        r.value.clone()
                    };
                let mut s = format!("{},{},{}", r.rule_type.as_surge_keyword(), value, r.group);
                if !r.extra_flags.is_empty() {
                    s.push(',');
                    s.push_str(&r.extra_flags)
                }
                if !r.note.is_empty() {
                    s.push_str(" # ");
                    s.push_str(&r.note)
                }
                if !r.enabled {
                    s.insert_str(0, OFF)
                }
                lines.push(s);
                if r.id == until {
                    break;
                }
            }
        }
        lines.join("\n") + "\n"
    }
    /// 展开主配置里的本地引用，并把本地模块规则合并进 [Rule] 后的完整配置文本。
    /// `redact` 为 true 时隐藏私有链接的路径/参数与节点凭据。
    pub fn render_final_config(&self, redact: bool) -> String {
        let Some(d) = &self.draft else {
            return String::new();
        };
        let Some((main_path, main_bytes)) = d.main_profile() else {
            return String::new();
        };
        let Ok(main_text) = std::str::from_utf8(main_bytes) else {
            return String::new();
        };
        if let Some(tpl) = &d.mihomo_template {
            let rendered = mihomo::yaml::splice_mihomo_rules(
                main_text,
                tpl,
                self.baseline_rules.len(),
                &self.rules,
                true,
            );
            return if redact {
                mihomo::yaml::mask_mihomo_yaml(&rendered)
            } else {
                rendered
            };
        }
        let merged = self.render_sections(false, true);
        let (overlay, main_rules) = merged
            .strip_prefix("[Rule]\n")
            .and_then(|s| s.split_once("\0\n"))
            .unwrap_or(("", ""));
        let host_file = main_path
            .parent()
            .and_then(|dir| fs::read_to_string(dir.join(HOST_FILE)).ok());
        let host_include = format!("#!include {HOST_FILE}");
        let mut out: Vec<String> = Vec::new();
        let mut section = String::new();
        for line in main_text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                section = trimmed.to_ascii_lowercase();
                out.push(line.to_string());
                if section == "[rule]" {
                    push_rule_block(&mut out, overlay, main_rules, self.detached());
                }
                continue;
            }
            if section == "[rule]" {
                continue;
            }
            if section == "[host]" && trimmed == host_include {
                if let Some(body) = host_file.as_deref().and_then(host_body) {
                    out.push(format!(
                        "# ===== 本地 Host 文件 {HOST_FILE}（展开自 #!include）====="
                    ));
                    out.extend(body.lines().map(String::from));
                    continue;
                }
            }
            out.push(line.to_string());
        }
        let text = out.join("\n") + "\n";
        if redact { mask_config(&text) } else { text }
    }
}

fn push_rule_block(out: &mut Vec<String>, overlay: &str, main_rules: &str, detached: bool) {
    let overlay = overlay.trim_end_matches('\n');
    let main_rules = main_rules.trim_end_matches('\n');
    let mut any = false;
    if !overlay.is_empty() {
        out.push("# ===== 本地模块 SurgePilot.sgmodule（模块规则，优先于主配置）=====".into());
        out.extend(overlay.lines().map(String::from));
        any = true;
    }
    if !main_rules.is_empty() {
        if any {
            out.push(String::new());
        }
        out.push(
            if detached {
                "# ===== 独立规则文件 SurgePilot.dconf（展开自 #!include）====="
            } else {
                "# ===== 主配置规则 ====="
            }
            .into(),
        );
        out.extend(main_rules.lines().map(String::from));
        any = true;
    }
    if any {
        out.push(String::new());
    }
}

fn host_body(text: &str) -> Option<String> {
    let mut lines = text.lines();
    if !lines.next()?.trim().eq_ignore_ascii_case("[Host]") {
        return None;
    }
    let rest = lines.collect::<Vec<_>>().join("\n");
    if rest.trim().is_empty() {
        return None;
    }
    Some(rest)
}

pub(crate) fn mask_config(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        out.push_str(&mask_credentials(&mask_urls(line)));
        out.push('\n');
    }
    out
}

fn mask_url(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(u) => {
            let sensitive = !u.username().is_empty()
                || u.password().is_some()
                || u.query().is_some()
                || u.fragment().is_some()
                || !u.path().trim_matches('/').is_empty();
            if sensitive {
                format!("{}/…", u.origin().ascii_serialization())
            } else {
                raw.to_string()
            }
        }
        Err(_) => "<私有链接已隐藏>".into(),
    }
}

fn mask_urls(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        let rest = &lower[i..];
        let scheme_len = [("https://", 8), ("http://", 7)]
            .into_iter()
            .find(|(prefix, _)| rest.starts_with(prefix))
            .map(|(_, len)| len);
        let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if let (Some(n), true) = (scheme_len, boundary) {
            let mut end = i + n;
            while end < bytes.len()
                && !matches!(bytes[end], b' ' | b'\t' | b',' | b'"' | b'\'' | b'(' | b')')
            {
                end += 1;
            }
            out.push_str(&mask_url(&line[i..end]));
            i = end;
            continue;
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn mask_credentials(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        let mut hit = None;
        for key in SECRET_KEYS {
            if lower[i..].starts_with(key) {
                let before_ok = i == 0
                    || !(bytes[i - 1].is_ascii_alphanumeric()
                        || bytes[i - 1] == b'-'
                        || bytes[i - 1] == b'_');
                let sep = i + key.len();
                if before_ok && matches!(bytes.get(sep), Some(b'=' | b':')) {
                    // For YAML `key: value`, require end-of-line or whitespace/quote after `:`
                    // (avoid false-matching URLs or schemes like `token://`).
                    if bytes[sep] == b':' {
                        let next = bytes.get(sep + 1).copied();
                        if matches!(next, None | Some(b' ' | b'\t')) {
                            hit = Some((sep, b':'));
                            break;
                        }
                    } else {
                        hit = Some((sep, b'='));
                        break;
                    }
                }
            }
        }
        if let Some((sep, kind)) = hit {
            if kind == b':' {
                let mut val_start = sep + 1;
                while val_start < bytes.len() && matches!(bytes[val_start], b' ' | b'\t') {
                    val_start += 1;
                }
                let mut end = val_start;
                if matches!(bytes.get(val_start), Some(b'"' | b'\'')) {
                    let quote = bytes[val_start];
                    end += 1;
                    while end < bytes.len() && bytes[end] != quote {
                        end += 1;
                    }
                    if end < bytes.len() {
                        end += 1;
                    }
                } else {
                    while end < bytes.len()
                        && !matches!(bytes[end], b',' | b'}' | b']' | b'#')
                        && !bytes[end].is_ascii_whitespace()
                    {
                        end += 1;
                    }
                }
                out.push_str(&line[i..val_start]);
                if end > val_start {
                    out.push_str("***");
                }
                i = end;
            } else {
                let mut end = sep + 1;
                while end < bytes.len()
                    && bytes[end] != b','
                    && !bytes[end].is_ascii_whitespace()
                {
                    end += 1;
                }
                out.push_str(&line[i..=sep]);
                if end > sep + 1 {
                    out.push_str("***");
                }
                i = end;
            }
        } else {
            let ch = line[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}
impl SurgeWorkspace {
    pub(super) fn insertion_index(&self, clean: &str, kind: RuleType) -> usize {
        let anchor = self
            .draft
            .as_ref()
            .map(|d| {
                d.template
                    .iter()
                    .take_while(|s| !matches!(s, Slot::Insert))
                    .filter(|s| matches!(s, Slot::Editable(_)))
                    .count()
            })
            .unwrap_or(0) as u64;
        let normal = self
            .rules
            .iter()
            .position(|r| r.id > anchor && r.id <= self.baseline_rules.len() as u64)
            .unwrap_or(self.rules.len());
        if kind.is_app() {
            return normal;
        }
        self.rules
            .iter()
            .position(|r| match r.rule_type {
                RuleType::DomainSuffix => {
                    clean.ends_with(&format!(".{}", r.value))
                        || (kind == RuleType::Domain && r.value == clean)
                }
                RuleType::DomainKeyword => clean.contains(&r.value),
                _ => false,
            })
            .map_or(normal, |i| i.min(normal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAIN: &str = "[Rule]\nRULE-SET,LAN,DIRECT\nDOMAIN-SUFFIX,huggingface.co,XFX\nDEST-PORT,22,DIRECT\nDOMAIN,downloads.claude.ai,REJECT\nDOMAIN-SUFFIX,claude.ai,Claude\nRULE-SET,https://example.org/private,AI\nFINAL,Proxy,dns-failed\n[Host]\n";
    fn setup() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("AI.conf"), MAIN).unwrap();
        fs::write(
            d.path().join("SurgePilot.sgmodule"),
            "[Rule]\nDOMAIN-SUFFIX,github.com,XFX\n",
        )
        .unwrap();
        d
    }
    fn load(d: &tempfile::TempDir) -> SurgeWorkspace {
        SurgeWorkspace::from_profile("AI".into(), vec![], d.path(), &d.path().join("private"))
    }
    #[test]
    fn retains_precedence() {
        let d = setup();
        let w = load(&d);
        assert_eq!(
            w.render_rules(false),
            MAIN.replace("[Rule]\n", "[Rule]\nDOMAIN-SUFFIX,github.com,XFX\n")
                .replace("[Host]\n", "")
        );
        assert!(!w.render_rules(true).contains("example.org"));
        assert_eq!(
            w.find_active_override("downloads.claude.ai", RuleType::DomainSuffix)
                .unwrap()
                .group,
            "REJECT"
        );
    }
    #[test]
    fn round_trip() {
        let d = setup();
        let mut w = load(&d);
        w.toggle_rule(1);
        w.save_draft_only().unwrap();
        let mut w = load(&d);
        assert!(!w.rules[0].enabled);
        assert_eq!(w.compute_changes().len(), 1);
        assert!(!w.render_rules(false).contains("github"));
        w.toggle_rule(1);
        w.save_draft_only().unwrap();
        assert!(load(&d).compute_changes().is_empty());
        assert_eq!(fs::read_to_string(d.path().join("AI.conf")).unwrap(), MAIN);
        assert_eq!(
            fs::read_to_string(d.path().join("SurgePilot.sgmodule")).unwrap(),
            "[Rule]\nDOMAIN-SUFFIX,github.com,XFX\n"
        );
    }
    #[test]
    fn edits_rule_in_place_and_flags() {
        let d = setup();
        let mut w = load(&d);
        let module_rule = w.rules[0].clone();
        assert_eq!(module_rule.value, "github.com");
        assert_eq!(module_rule.extra_flags, "");
        w.update_rule(
            module_rule.id,
            RuleType::DomainSuffix,
            "github.com",
            "XFX",
            "extended-matching",
            "域名快捷分流",
        )
        .unwrap();
        assert!(
            w.render_rules(false)
                .contains("DOMAIN-SUFFIX,github.com,XFX,extended-matching # 域名快捷分流")
        );
        assert_eq!(w.compute_changes().len(), 1);
        assert!(matches!(w.compute_changes()[0], ChangeItem::Updated { .. }));
        assert!(
            w.update_rule(
                module_rule.id,
                RuleType::DomainSuffix,
                "github.com",
                "XFX",
                "",
                "备注###\n注入",
            )
            .is_err()
        );
        assert!(w.undo());
        assert_eq!(w.rules[0], module_rule);
    }

    #[test]
    fn rejects_duplicate_rule_edit() {
        let d = setup();
        let mut w = load(&d);
        let id = w.rules[0].id;
        w.upsert_rule("example.com", RuleType::DomainSuffix, "DIRECT", "");
        assert!(
            w.update_rule(id, RuleType::DomainSuffix, "example.com", "DIRECT", "", "")
                .is_err()
        );
        assert_eq!(w.rules[0].value, "github.com");
    }

    #[test]
    fn quoted_process_rule_round_trips_and_edits() {
        let d = setup();
        let main = "[Rule]\nPROCESS-NAME,\"/Applications/Google Chrome.app/\",AI,include-children\nFINAL,Proxy\n";
        fs::write(d.path().join("AI.conf"), main).unwrap();
        fs::remove_file(d.path().join("SurgePilot.sgmodule")).unwrap();
        let mut w = load(&d);
        assert_eq!(w.rules[0].value, "/Applications/Google Chrome.app/");
        assert_eq!(w.rules[0].extra_flags, "include-children");
        assert_eq!(w.render_rules(false), main);
        w.update_rule(
            w.rules[0].id,
            RuleType::ProcessName,
            "/Applications/Google Chrome.app/",
            "AI",
            "include-children",
            "浏览器",
        )
        .unwrap();
        assert!(w.render_rules(false).contains(
            "PROCESS-NAME,\"/Applications/Google Chrome.app/\",AI,include-children # 浏览器"
        ));
    }

    #[test]
    fn toggles_flags_without_dropping_others() {
        let d = setup();
        let mut w = load(&d);
        let id = w.rules[0].id;
        w.update_rule(
            id,
            RuleType::DomainSuffix,
            "github.com",
            "XFX",
            "no-resolve,extended-matching",
            "note",
        )
        .unwrap();
        w.update_rule_flag(id, "extended-matching", false).unwrap();
        assert_eq!(w.rules[0].extra_flags, "no-resolve");
        w.update_rule_flag(id, "extended-matching", true).unwrap();
        assert_eq!(w.rules[0].extra_flags, "no-resolve,extended-matching");
        assert!(rule_has_flag(&w.rules[0].extra_flags, "NO-RESOLVE"));
        assert_eq!(
            set_rule_flag("no-resolve,extended-matching", "extended-matching", true),
            "no-resolve,extended-matching"
        );
    }

    #[test]
    fn edit_module_rule_round_trips_final_config() {
        let d = final_setup();
        let mut w = load(&d);
        let id = w.rules[0].id;
        w.update_rule(
            id,
            RuleType::DomainSuffix,
            "github.com",
            "XFX",
            "extended-matching",
            "域名快捷分流",
        )
        .unwrap();
        assert!(
            w.render_final_config(false)
                .contains("DOMAIN-SUFFIX,github.com,XFX,extended-matching # 域名快捷分流")
        );
        w.save_draft_only().unwrap();
        let mut w = load(&d);
        assert_eq!(w.rules[0].extra_flags, "extended-matching");
        assert!(
            w.render_rules(false)
                .contains("DOMAIN-SUFFIX,github.com,XFX,extended-matching")
        );
        w.toggle_rule(id);
        assert_eq!(w.compute_changes().len(), 2);
    }

    #[test]
    fn staged_diff_against_saved_snapshot() {
        let d = setup();
        let mut w = load(&d);
        let initial_saved = w.rules.clone();
        w.upsert_rule("openai.com", RuleType::DomainSuffix, "AI", "AI");
        assert_eq!(w.compute_changes_against(&initial_saved).len(), 1);
        // Simulate publishing the first batch: saved snapshot advances.
        let after_first_publish = w.rules.clone();
        assert!(w.compute_changes_against(&after_first_publish).is_empty());
        assert_eq!(w.compute_changes().len(), 1);
        // Stage a second batch (toggle + group move).
        w.toggle_rule(1);
        let second_pending = w.compute_changes_against(&after_first_publish);
        assert_eq!(second_pending.len(), 1);
        assert!(matches!(
            second_pending[0],
            ChangeItem::Toggled { enabled: false, .. }
        ));
    }

    #[test]
    fn concurrent() {
        let d = setup();
        let mut a = load(&d);
        let mut b = load(&d);
        a.toggle_rule(2);
        a.save_draft_only().unwrap();
        assert!(b.save_draft_only().is_err());
        fs::write(d.path().join("AI.conf"), "changed").unwrap();
        assert!(a.save_draft_only().is_err());
    }
    #[test]
    fn invalid_draft() {
        let d = setup();
        load(&d).save_draft_only().unwrap();
        let path = d.path().join("private/AI.draft.json");
        fs::write(&path, "broken").unwrap();
        let mut w = load(&d);
        assert!(w.error.is_some());
        assert!(w.save_draft_only().is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "broken");
    }
    #[test]
    fn child_and_undo() {
        let d = setup();
        let mut w = load(&d);
        let old = w.render_rules(false);
        w.upsert_rule("https://cdn.huggingface.co?x=1", RuleType::Domain, "AI", "");
        let out = w.render_rules(false);
        assert!(
            out.find("cdn.huggingface").unwrap() < out.find("DOMAIN-SUFFIX,huggingface").unwrap()
        );
        assert!(out.find("LAN").unwrap() < out.find("cdn.").unwrap());
        assert!(w.undo());
        assert_eq!(old, w.render_rules(false));
        w.upsert_rule("x.example.org", RuleType::Domain, "AI", "");
        let out = w.render_rules(false);
        assert!(out.find("22,DIRECT").unwrap() < out.find("x.example").unwrap());
    }
    #[test]
    fn urls() {
        assert_eq!(
            normalize_input("HTTPS://Example.org?x=1", RuleType::Domain),
            "example.org"
        );
        for s in [
            "a,b",
            "foo\nDOMAIN,bar",
            "https://user:pw@example.org",
            "bad host",
        ] {
            assert_eq!(normalize_input(s, RuleType::Domain), "");
        }
        assert_eq!(
            mask_sensitive_url("https://a.org/s/secret?k=2"),
            "https://a.org/…"
        );
    }
    #[test]
    fn cli() {
        let f = "Matched rule: FINAL,Proxy,dns-failed";
        let exp = parse_explanation(f, "x");
        assert_eq!(exp.policy_group, "Proxy");
        assert!(exp.is_final_fallback());
        assert!(!exp.is_ruleset_match());
        assert_eq!(
            parse_explanation(
                "Decision path:\n  小飞象 (手动选择策略组) -> HK\nFinal policy: HK",
                "x"
            )
            .policy_group,
            "小飞象"
        );
        let china = parse_explanation(
            "Matched rule: RULE-SET,https://testingcf.jsdelivr.net/gh/blackmatrix7/ios_rule_script@master/rule/Clash/ChinaMax/ChinaMax.list,DIRECT\n\
Rule source: SurgePilot.dconf:123\n\
Matched in rule set: IP-CIDR contains 110.242.74.102 (in https://testingcf.jsdelivr.net/gh/blackmatrix7/ios_rule_script@master/rule/Clash/ChinaMax/ChinaMax.list)\n\
Final policy: DIRECT (DIRECT)\n\
Duration: 2.45 ms\n\
Notes:\n\
  Sub-rule matched: IP-CIDR(in ChinaMax.list)\n\
  Rule matched: RULE-SET ChinaMax.list",
            "baidu.com",
        );
        assert!(china.is_ruleset_match());
        assert!(!china.is_final_fallback());
        assert_eq!(china.ruleset_name, "ChinaMax.list");
        assert_eq!(china.matched_subrule, "IP-CIDR contains 110.242.74.102");
        assert_eq!(china.display_rule(), "RULE-SET · ChinaMax.list");
        assert_eq!(china.policy_group, "DIRECT");
        assert_eq!(china.final_node, "DIRECT (DIRECT)");
        assert_eq!(china.rule_source, "SurgePilot.dconf:123");

        let direct_commented = parse_explanation(
            "Matched rule: DOMAIN,user.tagss14.pro,DIRECT # 域名快捷分流\n\
Rule source: SurgePilot.dconf:20\n\
Decision path:\n\
  (no group resolution involved)\n\
Final policy: DIRECT (DIRECT)\n",
            "user.tagss14.pro",
        );
        assert_eq!(direct_commented.policy_group, "DIRECT");
        assert_eq!(
            direct_commented.matched_rule,
            "DOMAIN,user.tagss14.pro,DIRECT"
        );
        assert_eq!(direct_commented.final_node, "DIRECT (DIRECT)");

        assert_eq!(
            parse_explanation(
                "Matched rule: DOMAIN,example.com,REJECT#inline\nFinal policy: REJECT (REJECT)",
                "example.com",
            )
            .policy_group,
            "REJECT"
        );
        assert_eq!(
            parse_explanation(
                "Matched rule: RULE-SET,https://a.org/list.txt#v1,DIRECT # 备注\nFinal policy: DIRECT (DIRECT)",
                "example.com",
            )
            .policy_group,
            "DIRECT"
        );

        assert_eq!(
            safe_ruleset_display_name(
                "https://testingcf.jsdelivr.net/gh/blackmatrix7/ChinaMax.list"
            )
            .as_deref(),
            Some("ChinaMax.list")
        );
        assert_eq!(
            safe_ruleset_display_name("https://private.example.com/ChinaMax.list?token=secret"),
            None
        );
        assert_eq!(
            safe_ruleset_display_name("https://user:pw@private.example.com/ChinaMax.list"),
            None
        );
    }

    #[test]
    fn upsert_rule_with_options_sets_flags_and_note() {
        let d = setup();
        let mut w = load(&d);
        let clean = w
            .upsert_rule_with_options(
                "baidu.com",
                RuleType::DomainSuffix,
                "DIRECT",
                "extended-matching",
                "百度直连",
            )
            .unwrap();
        assert_eq!(clean, "baidu.com");
        let added = w
            .rules
            .iter()
            .find(|r| r.value == "baidu.com")
            .expect("rule inserted");
        assert_eq!(added.group, "DIRECT");
        assert_eq!(added.extra_flags, "extended-matching");
        assert_eq!(added.note, "百度直连");
        assert!(
            w.upsert_rule_with_options("baidu.com", RuleType::DomainSuffix, "", "", "")
                .is_err()
        );
    }
    #[test]
    fn later_parent_does_not_hide_child() {
        let d = setup();
        let mut w = load(&d);
        w.upsert_rule("cdn.example.org", RuleType::Domain, "AI", "");
        w.upsert_rule("example.org", RuleType::DomainSuffix, "DIRECT", "");
        assert_eq!(
            w.find_active_override("cdn.example.org", RuleType::DomainSuffix)
                .unwrap()
                .group,
            "AI"
        );
    }
    #[test]
    fn no_module() {
        let d = setup();
        fs::remove_file(d.path().join("SurgePilot.sgmodule")).unwrap();
        let mut w = load(&d);
        w.save_draft_only().unwrap();
        assert!(!d.path().join("SurgePilot.sgmodule").exists());
    }
    const FINAL_MAIN: &str = "[General]\nencrypted-dns-server = https://1.1.1.1/dns-query\n[Proxy]\nNode = ss, 1.2.3.4, 443, password=topsecret, obfs=http\n#!include https://user:pw@sub.example.com/link?token=abc\n[Proxy Group]\nProxy = select, url=http://www.gstatic.com/generate_204, interval=300\n[Rule]\n#!include SurgePilot.dconf\n\n[Host]\n#!include SurgePilot-Host.dconf\n#!include https://lists.example.com/hosts.txt?key=xyz\n[URL Rewrite]\n^https?://(www.)?(g|google).cn http://www.google.com 302\n";
    const FINAL_DCONF: &str = "[Rule]\n# 本地优先\nRULE-SET,LAN,DIRECT\nDOMAIN-SUFFIX,hf.co,小飞象,extended-matching\nRULE-SET,https://rules.example.com/set.list?token=s,AI\nFINAL,Proxy,dns-failed\n";
    const FINAL_HOST: &str =
        "[Host]\n# 本地映射\n*.example.org = server:223.5.5.5\nexample.org = server:223.5.5.5\n";
    fn final_setup() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("AI.conf"), FINAL_MAIN).unwrap();
        fs::write(d.path().join("SurgePilot.dconf"), FINAL_DCONF).unwrap();
        fs::write(d.path().join("SurgePilot-Host.dconf"), FINAL_HOST).unwrap();
        fs::write(
            d.path().join("SurgePilot.sgmodule"),
            "#!name=Surge Pilot 路由覆写\n[Rule]\nDOMAIN-SUFFIX,github.com,XFX # 域名快捷分流\n# surge-pilot-disabled: DOMAIN,off.example.com,DIRECT\n",
        )
        .unwrap();
        d
    }
    #[test]
    fn final_config_merges_local_sources() {
        let d = final_setup();
        let w = load(&d);
        assert!(w.detached());
        let expected = "[General]\nencrypted-dns-server = https://1.1.1.1/dns-query\n[Proxy]\nNode = ss, 1.2.3.4, 443, password=topsecret, obfs=http\n#!include https://user:pw@sub.example.com/link?token=abc\n[Proxy Group]\nProxy = select, url=http://www.gstatic.com/generate_204, interval=300\n[Rule]\n# ===== 本地模块 SurgePilot.sgmodule（模块规则，优先于主配置）=====\nDOMAIN-SUFFIX,github.com,XFX # 域名快捷分流\n# surge-pilot-disabled: DOMAIN,off.example.com,DIRECT\n\n# ===== 独立规则文件 SurgePilot.dconf（展开自 #!include）=====\n# 本地优先\nRULE-SET,LAN,DIRECT\nDOMAIN-SUFFIX,hf.co,小飞象,extended-matching\nRULE-SET,https://rules.example.com/set.list?token=s,AI\nFINAL,Proxy,dns-failed\n\n[Host]\n# ===== 本地 Host 文件 SurgePilot-Host.dconf（展开自 #!include）=====\n# 本地映射\n*.example.org = server:223.5.5.5\nexample.org = server:223.5.5.5\n#!include https://lists.example.com/hosts.txt?key=xyz\n[URL Rewrite]\n^https?://(www.)?(g|google).cn http://www.google.com 302\n";
        assert_eq!(w.render_final_config(false), expected);
    }
    #[test]
    fn final_config_redacts_private_links_and_credentials() {
        let d = final_setup();
        let w = load(&d);
        let out = w.render_final_config(true);
        for secret in [
            "topsecret",
            "user:pw",
            "sub.example.com/link",
            "token=abc",
            "generate_204",
            "token=s",
            "set.list",
            "key=xyz",
        ] {
            assert!(!out.contains(secret), "泄露了 {secret}:\n{out}");
        }
        for kept in [
            "encrypted-dns-server = https://1.1.1.1/…",
            "password=***",
            "#!include https://sub.example.com/…",
            "url=http://www.gstatic.com/…",
            "RULE-SET,https://rules.example.com/…,AI",
            "#!include https://lists.example.com/…",
            "http://www.google.com 302",
            "DOMAIN-SUFFIX,github.com,XFX # 域名快捷分流",
            "*.example.org = server:223.5.5.5",
        ] {
            assert!(out.contains(kept), "缺少 {kept}:\n{out}");
        }
    }
    #[test]
    fn final_config_reflects_edits_and_missing_host() {
        let d = final_setup();
        fs::remove_file(d.path().join("SurgePilot-Host.dconf")).unwrap();
        let mut w = load(&d);
        let out = w.render_final_config(false);
        assert!(out.contains("[Host]\n#!include SurgePilot-Host.dconf\n"));
        w.toggle_rule(1);
        w.upsert_rule("new.example.com", RuleType::DomainSuffix, "Proxy", "");
        let out = w.render_final_config(false);
        assert!(out.contains("# surge-pilot-disabled: DOMAIN-SUFFIX,github.com,XFX"));
        assert!(out.contains("DOMAIN-SUFFIX,new.example.com,Proxy,extended-matching"));
    }
    #[test]
    fn final_config_without_draft_or_module() {
        let d = final_setup();
        let inline = load(&setup());
        let out = inline.render_final_config(false);
        assert!(out.contains("[Rule]\n# ===== 本地模块 SurgePilot.sgmodule"));
        assert!(out.contains("# ===== 主配置规则 =====\nRULE-SET,LAN,DIRECT"));
        assert!(!out.contains("独立规则文件"));
        fs::remove_file(d.path().join("SurgePilot.sgmodule")).unwrap();
        let no_mod = load(&d).render_final_config(false);
        assert!(!no_mod.contains("本地模块"));
        assert!(no_mod.contains("[Rule]\n# ===== 独立规则文件"));
        fs::create_dir_all(d.path().join("private")).unwrap();
        fs::write(d.path().join("private/AI.draft.json"), "broken").unwrap();
        assert_eq!(load(&d).render_final_config(false), "");
    }
    #[test]
    fn redacts_only_private_urls() {
        let line = "Proxy = select, url=http://www.gstatic.com/generate_204, x=https://a.org, y=https://u:p@b.org/";
        assert_eq!(
            mask_urls(line),
            "Proxy = select, url=http://www.gstatic.com/…, x=https://a.org, y=https://b.org/…"
        );
        assert_eq!(
            mask_credentials(
                "N = ss, 1.2.3.4, 443, encrypt-method=aes-128-gcm, password=abc, obfs-password=x, psk=, token=t"
            ),
            "N = ss, 1.2.3.4, 443, encrypt-method=aes-128-gcm, password=***, obfs-password=***, psk=, token=***"
        );
    }
}
