use super::*;
mod publish;
const OFF: &str = "# surge-pilot-disabled: ";
use std::io::{self, Write};
use std::os::unix::fs::DirBuilderExt;

#[derive(Clone, Debug)]
pub(super) struct Draft {
    path: PathBuf,
    previous: Option<Vec<u8>>,
    template: Vec<Slot>,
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
                parent_profile,
                sources: vec![(profile, Some(raw)), (module, overlay)],
            },
            state,
        ))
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
    fn store(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        let dir = self.path.parent().unwrap();
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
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
        assert_eq!(parse_explanation(f, "x").policy_group, "Proxy");
        assert_eq!(
            parse_explanation(
                "Decision path:\n  小飞象 (手动选择策略组) -> HK\nFinal policy: HK",
                "x"
            )
            .policy_group,
            "小飞象"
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
}
