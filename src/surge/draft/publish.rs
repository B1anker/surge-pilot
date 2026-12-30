mod group_source;
mod proxies;
mod subscription;
use super::*;
type Result<T> = std::result::Result<T, String>;
trait Backend {
    fn run(&self, args: &[&str]) -> Result<String>;
}
struct Surge;
impl Backend for Surge {
    fn run(&self, args: &[&str]) -> Result<String> {
        let o = Command::new(SURGE_CLI_PATH)
            .args(args)
            .output()
            .map_err(|_| "无法启动 Surge CLI")?;
        if !o.status.success() {
            return Err(format!("Surge {} 失败", args[0]));
        }
        String::from_utf8(o.stdout).map_err(|_| "无法读取 Surge 输出".into())
    }
}
fn io_err(_: io::Error) -> String {
    "无法读写配置或备份".into()
}
fn body(bytes: &[u8]) -> Result<&str> {
    section(std::str::from_utf8(bytes).map_err(|_| "配置编码异常")?).map_err(io_err)
}
fn replace(bytes: &[u8], content: &str) -> Result<Vec<u8>> {
    let old = body(bytes)?;
    let pos = old.as_ptr() as usize - bytes.as_ptr() as usize;
    let tail = &bytes[pos + old.len()..];
    Ok([&bytes[..pos], content.as_bytes(), tail].concat())
}
fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(io_err)?;
    tmp.write_all(bytes).map_err(io_err)?;
    tmp.as_file().sync_all().map_err(io_err)?;
    tmp.persist(path).map_err(|_| "原子替换失败")?;
    Ok(())
}
fn revision(api: &impl Backend, name: &str, d: &Draft) -> Result<String> {
    if api.run(&["profile", "current"])?.trim() != format!("Current Profile: {name}") {
        return Err("当前配置已切换，请重新打开".into());
    }
    d.check_parent().map_err(|_| "主配置已变化，请重新打开")?;
    let owner = d.sources[0]
        .0
        .file_name()
        .and_then(|x| x.to_str())
        .ok_or("无法确定规则文件")?;
    let list = api.run(&["profile", "section", "list"])?;
    list.lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("[Rule]")?
                .trim()
                .strip_prefix(&format!("{owner},"))?
                .split_once("revision ")
                .map(|(_, r)| r.trim().to_string())
        })
        .ok_or_else(|| "当前规则段不可编辑".into())
}
fn check_module(api: &impl Backend, path: &Path) -> Result<()> {
    let info = api.run(&["module", "show", "Surge Pilot 路由覆写"])?;
    if !info.lines().any(|l| l == "Enabled: yes")
        || !info
            .lines()
            .any(|l| l == format!("Path: {}", path.display()))
    {
        return Err("本地模块未启用或路径已变化".into());
    }
    let disk = fs::read(path).map_err(io_err)?;
    if body(info.as_bytes())?.trim() != body(&disk)?.trim() {
        return Err("模块与运行版本不一致".into());
    }
    Ok(())
}
fn set_rules(api: &impl Backend, rev: &str, content: &str) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new().map_err(io_err)?;
    tmp.write_all(content.as_bytes()).map_err(io_err)?;
    api.run(&[
        "profile",
        "section",
        "set",
        "Rule",
        tmp.path().to_str().ok_or("临时路径错误")?,
        rev,
    ])?;
    Ok(())
}
fn same_except_rules(a: &[u8], b: &[u8]) -> bool {
    match (replace(a, ""), replace(b, "")) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}
impl SurgeWorkspace {
    pub fn ready_for_live(&self) -> Result<()> {
        let api = Surge;
        let d = self.draft.as_ref().ok_or("基线不可用")?;
        let [(_profile, Some(raw)), (module, overlay)] = d.sources.as_slice() else {
            return Err("来源不可用".into());
        };
        revision(&api, &self.active_profile_name, d)?;
        let text = self.render_sections(false, true);
        let (extra, main) = text
            .strip_prefix("[Rule]\n")
            .and_then(|s| s.split_once("\0\n"))
            .ok_or("无法读取边界")?;
        if let Some(bytes) = overlay {
            check_module(&api, module)?;
            if body(bytes)?.trim() != extra.trim() {
                return Err("模块无法无损导入".into());
            }
        }
        if body(raw)?.trim() != main.trim()
            || api.run(&["profile", "section", "get", "Rule"])?.trim() != main.trim()
        {
            return Err("主规则无法无损导入".into());
        }
        api.run(&["--check", d.root_profile().to_str().ok_or("路径错误")?])?;
        Ok(())
    }
    pub fn publish(&mut self, previous: &[OverrideRule]) -> Result<Vec<RouteExplain>> {
        if self.draft.as_ref().is_some_and(Draft::is_mihomo) {
            return self.publish_mihomo(previous);
        }
        self.commit_with(previous, &Surge)
    }

    fn publish_mihomo(&mut self, previous: &[OverrideRule]) -> Result<Vec<RouteExplain>> {
        if self.is_draft_mode || self.error.is_some() {
            return Err("当前工作区为只读或草稿模式".into());
        }
        if previous == self.rules {
            return Ok(vec![]);
        }
        for r in &self.rules {
            if previous.contains(r) {
                continue;
            }
            if r.value.contains(['\r', '\n', '#'])
                || r.note.contains(['\r', '\n'])
                || r.group.contains([',', '#', '\r', '\n'])
                || r.extra_flags.contains(['\r', '\n'])
                || r.value.is_empty()
            {
                return Err("规则格式无效".into());
            }
        }
        let d = self.draft.as_ref().ok_or("缺少配置基线")?;
        let Some(tpl) = d.mihomo_template.as_ref() else {
            return Err("缺少 mihomo YAML 模板".into());
        };
        let Some((cfg_path, Some(raw_bytes))) = d.sources.first() else {
            return Err("缺少 mihomo 配置文件".into());
        };
        let cfg_path = cfg_path.clone();
        let raw_bytes = raw_bytes.clone();
        let raw_text = std::str::from_utf8(&raw_bytes).map_err(|_| "配置编码异常")?;
        let next_yaml = mihomo::yaml::splice_mihomo_rules(
            raw_text,
            tpl,
            self.baseline_rules.len(),
            &self.rules,
            true,
        );
        if next_yaml.as_bytes() == raw_bytes.as_slice() {
            return Ok(vec![]);
        }

        let dir = d.path.parent().ok_or("缺少应用数据目录")?.to_path_buf();
        crate::platform::create_private_dir(&dir, true).map_err(io_err)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(".lock"))
            .map_err(io_err)?;
        lock.try_lock().map_err(|_| "其他窗口正在应用配置")?;

        if optional(&cfg_path).map_err(io_err)?.as_deref() != Some(raw_bytes.as_slice()) {
            return Err("YAML 配置已被外部修改，请重新打开".into());
        }
        if optional(&d.path).map_err(io_err)? != d.previous {
            return Err("草稿已变化，请重新打开".into());
        }

        // Backup current config.yaml before replacing
        let backups = dir.join("backups");
        crate::platform::create_private_dir(&backups, true).map_err(io_err)?;
        let snap = backups.join(format!(
            "Rules_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        crate::platform::create_private_dir(&snap, false).map_err(io_err)?;
        let fname = cfg_path
            .file_name()
            .ok_or("配置文件名无效")?;
        atomic(&snap.join(fname), &raw_bytes)?;

        // Write updated YAML atomically and reload mihomo
        atomic(&cfg_path, next_yaml.as_bytes())?;
        if let Err(err) = mihomo::reload_config(&cfg_path) {
            let restored = atomic(&cfg_path, &raw_bytes)
                .and_then(|_| mihomo::reload_config(&cfg_path));
            if restored.is_err() {
                self.error = Some("恢复未确认，已锁定编辑，请检查备份和 config.yaml".into());
                return Err(format!("mihomo 重载失败且回滚未确认：{err}"));
            }
            return Err(format!("mihomo 重载失败，已恢复原配置：{err}"));
        }

        // Verify newly added/edited domain rules via mihomo explain
        let mut verified = Vec::new();
        for r in &self.rules {
            if previous.contains(r) {
                continue;
            }
            if r.enabled
                && matches!(r.rule_type, RuleType::Domain | RuleType::DomainSuffix)
                && r.value.contains('.')
            {
                let mut q = r.value.clone();
                if r.rule_type == RuleType::DomainSuffix
                    && self
                        .rules
                        .iter()
                        .any(|o| o.enabled && o.rule_type == RuleType::Domain && o.value == r.value)
                {
                    q = format!("surge-pilot-check.{}", r.value);
                }
                if let Ok(info) = mihomo::explain_domain(&q) {
                    verified.push(info);
                }
            }
        }

        // Refresh in-memory baseline & template so subsequent edits stay lossless
        let next_tpl = mihomo::yaml::parse_mihomo_rules_template(&next_yaml);
        let next_baseline = next_tpl.baseline.clone();
        let next_id = next_baseline.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        if let Some(d_mut) = self.draft.as_mut() {
            d_mut.mihomo_template = Some(next_tpl);
            d_mut.sources = vec![(cfg_path, Some(next_yaml.into_bytes()))];
        }
        self.baseline_rules = next_baseline.clone();
        self.rules = next_baseline;
        self.next_id = next_id;
        Ok(verified)
    }
    fn commit_with(
        &mut self,
        previous: &[OverrideRule],
        api: &impl Backend,
    ) -> Result<Vec<RouteExplain>> {
        if self.is_draft_mode || self.error.is_some() {
            return Err("当前工作区为只读或草稿模式".into());
        }
        if previous == self.rules {
            return Ok(vec![]);
        }
        let rendered = self.render_sections(false, true);
        let (overlay, main) = rendered
            .strip_prefix("[Rule]\n")
            .and_then(|s| s.split_once("\0\n"))
            .ok_or("配置分段异常")?;
        let d = self.draft.as_ref().ok_or("缺少配置基线")?;
        let dir = d.path.parent().unwrap();
        crate::platform::create_private_dir(dir, true).map_err(io_err)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(".lock"))
            .map_err(io_err)?;
        lock.try_lock().map_err(|_| "其他窗口正在应用配置")?;
        let name = &self.active_profile_name;
        let rev = revision(api, name, d)?;
        let [(profile, Some(raw)), (module, old_module)] = d.sources.as_slice() else {
            return Err("配置来源异常".into());
        };
        if old_module.is_some() {
            check_module(api, module)?
        }
        let current = api.run(&["profile", "section", "get", "Rule"])?;
        if current.trim() != body(raw)?.trim() {
            return Err("磁盘与运行配置不一致".into());
        }
        let change_main = main.trim() != current.trim();
        let change_module = if let Some(bytes) = old_module {
            body(bytes)?.trim() != overlay.trim()
        } else {
            false
        };
        if !change_module && !change_main {
            return Ok(vec![]);
        }
        let mut targets = Vec::new();
        for r in &self.rules {
            if previous.contains(r) {
                continue;
            }
            if r.value.contains(['\r', '\n', '#'])
                || r.note.contains(['\r', '\n'])
                || r.group.contains([',', '#', '\r', '\n'])
                || r.extra_flags.contains(['\r', '\n'])
                || r.value.is_empty()
            {
                return Err("规则格式无效".into());
            }
            if r.enabled
                && matches!(r.rule_type, RuleType::Domain | RuleType::DomainSuffix)
                && r.value.contains('.')
            {
                targets.push((r.value.clone(), r.group.clone(), r.rule_type));
            }
        }
        let check_sources = || -> Result<()> {
            d.check_parent().map_err(io_err)?;
            for (path, expected) in &d.sources {
                if optional(path).map_err(io_err)? != *expected {
                    return Err("配置已被其他窗口修改，请重新打开".into());
                }
            }
            if optional(&d.path).map_err(io_err)? != d.previous {
                return Err("草稿已变化，请重新打开".into());
            }
            Ok(())
        };
        check_sources()?;
        let backups = dir.join("backups");
        crate::platform::create_private_dir(&backups, true).map_err(io_err)?;
        let snap = backups.join(format!(
            "Rules_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        crate::platform::create_private_dir(&snap, false).map_err(io_err)?;
        if let Some((p, b)) = &d.parent_profile {
            atomic(&snap.join(p.file_name().unwrap()), b)?;
        }
        for (path, bytes) in &d.sources {
            if let Some(bytes) = bytes {
                atomic(&snap.join(path.file_name().unwrap()), bytes)?
            }
        }
        let candidate = old_module
            .as_ref()
            .map(|v| {
                replace(
                    v,
                    if v.ends_with(b"\n") {
                        overlay
                    } else {
                        overlay.trim_end()
                    },
                )
            })
            .transpose()?;
        check_sources()?;
        let result = (|| -> Result<(Vec<u8>, Vec<RouteExplain>)> {
            if change_main {
                set_rules(api, &rev, main)?
            }
            if change_module {
                revision(api, name, d)?;
                if optional(module).map_err(io_err)? != *old_module {
                    return Err("模块已变化".into());
                }
                atomic(module, candidate.as_ref().unwrap())?;
                api.run(&["reload"])?;
            }
            revision(api, name, d)?;
            let after = fs::read(profile).map_err(io_err)?;
            if !same_except_rules(raw, &after)
                || body(&after)?.trim() != main.trim()
                || api.run(&["profile", "section", "get", "Rule"])?.trim() != main.trim()
            {
                return Err("主配置读回不一致".into());
            }
            if change_module {
                check_module(api, module)?;
                if optional(module).map_err(io_err)? != candidate {
                    return Err("模块读回不一致".into());
                }
            }
            api.run(&["--check", d.root_profile().to_str().ok_or("配置路径异常")?])?;
            let mut verified = vec![];
            for (host, group, kind) in targets {
                let mut q = host.clone();
                if kind == RuleType::DomainSuffix
                    && self
                        .rules
                        .iter()
                        .any(|r| r.enabled && r.rule_type == RuleType::Domain && r.value == host)
                {
                    q = format!("surge-pilot-check.{host}")
                }
                let text = api.run(&["rule", "explain", &q])?;
                let info = parse_explanation(&text, &q);
                let dns_failed_final = info.is_final_fallback()
                    && text.lines().any(|l| {
                        l.trim()
                            .eq_ignore_ascii_case("DNS lookup failed, use FINAL rule")
                    });
                if dns_failed_final {
                    continue;
                }
                if info.policy_group != group
                    || info.final_node.is_empty()
                    || info.final_node.contains("SUBSTITUTE")
                {
                    let actual = if !info.matched_rule.is_empty() {
                        format!("（实际命中 {}）", info.matched_rule)
                    } else if !info.policy_group.is_empty() {
                        format!("（实际命中策略 {}）", info.policy_group)
                    } else {
                        String::new()
                    };
                    return Err(format!("{q} 未命中预期策略 {group}{actual}"));
                }
                verified.push(info)
            }
            if optional(profile).map_err(io_err)?.as_deref() != Some(after.as_slice())
                || optional(module).map_err(io_err)?.as_ref()
                    != if change_module {
                        candidate.as_ref()
                    } else {
                        old_module.as_ref()
                    }
            {
                return Err("校验期间配置已变化".into());
            }
            Ok((after, verified))
        })();
        match result {
            Ok((after, v)) => {
                let d = self.draft.as_mut().unwrap();
                d.sources[0].1 = Some(after);
                if change_module {
                    d.sources[1].1 = candidate
                }
                Ok(v)
            }
            Err(reason) => {
                let rollback = (|| -> Result<()> {
                    let rev = revision(api, name, d)?;
                    if change_module {
                        let now = optional(module).map_err(io_err)?;
                        if now != *old_module {
                            if now != candidate {
                                return Err("模块有并发修改".into());
                            }
                            atomic(module, old_module.as_ref().unwrap())?;
                            api.run(&["reload"])?;
                        }
                    }
                    if change_main {
                        let now = fs::read(profile).map_err(io_err)?;
                        if now != *raw {
                            if !same_except_rules(raw, &now) || body(&now)?.trim() != main.trim() {
                                return Err("主配置有并发修改".into());
                            }
                            let newrev = revision(api, name, d)?;
                            if newrev != rev {
                                return Err("配置版本已变化".into());
                            }
                            set_rules(api, &rev, &current)?;
                        }
                    }
                    if old_module.is_some() {
                        check_module(api, module)?
                    }
                    if api.run(&["profile", "section", "get", "Rule"])?.trim() != current.trim()
                        || optional(module).map_err(io_err)? != *old_module
                    {
                        return Err("回滚未确认".into());
                    }
                    Ok(())
                })();
                if rollback.is_err() {
                    self.error = Some("回滚未确认，请检查备份".into());
                    return Err(format!("{reason} · 回滚未确认，已锁定编辑"));
                }
                Err(format!("{reason} · 已确认原规则"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    pub(super) struct Fake {
        pub(super) dir: tempfile::TempDir,
        pub(super) fail: Cell<bool>,
    }
    impl Fake {
        pub(super) fn setup() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("AI.conf"),"[General]\n[Rule]\nRULE-SET,LAN,DIRECT\nDOMAIN-SUFFIX,huggingface.co,XFX\nDEST-PORT,22,DIRECT\nFINAL,Proxy\n[Host]\n").unwrap();
            fs::write(
                dir.path().join("SurgePilot.sgmodule"),
                "#!name=Surge Pilot 路由覆写\n[Rule]\nDOMAIN-SUFFIX,github.com,XFX\n",
            )
            .unwrap();
            Self {
                dir,
                fail: Cell::new(false),
            }
        }
        pub(super) fn workspace(&self) -> SurgeWorkspace {
            let mut w = SurgeWorkspace::from_profile(
                "AI".into(),
                vec![],
                self.dir.path(),
                &self.dir.path().join("app"),
            );
            w.is_draft_mode = false;
            w
        }
    }
    impl Backend for Fake {
        fn run(&self, args: &[&str]) -> Result<String> {
            let p = self.dir.path().join("AI.conf");
            let m = self.dir.path().join("SurgePilot.sgmodule");
            let p = if fs::read_to_string(&p)
                .unwrap()
                .contains("#!include SurgePilot.dconf")
            {
                self.dir.path().join("SurgePilot.dconf")
            } else {
                p
            };
            let raw = fs::read(&p).unwrap();
            Ok(match args {
                ["profile", "current"] => "Current Profile: AI".into(),
                ["profile", "section", "list"] => format!(
                    "[Rule]  {}, 5 lines, revision abc",
                    p.file_name().unwrap().to_str().unwrap()
                ),
                ["profile", "section", "get", "Rule"] => body(&raw)?.into(),
                ["profile", "section", "set", "Rule", path, "abc"] => {
                    let text = fs::read_to_string(path).unwrap();
                    atomic(&p, &replace(&raw, text.trim_end())?)?;
                    String::new()
                }
                ["module", "show", _] => format!(
                    "Enabled: yes\nPath: {}\n{}",
                    m.display(),
                    fs::read_to_string(&m).unwrap()
                ),
                ["reload"] | ["--check", _] => String::new(),
                ["rule", "explain", host] => {
                    if self.fail.get() {
                        return Err("mock failure".into());
                    }
                    let w = self.workspace();
                    let rule = w.find_active_override(host, RuleType::Domain).unwrap();
                    let group = &rule.group;
                    if matches!(group.as_str(), "DIRECT" | "REJECT" | "REJECT-TINYGIF") {
                        let mut line = format!(
                            "{},{},{}",
                            rule.rule_type.as_surge_keyword(),
                            rule.value,
                            rule.group
                        );
                        if !rule.extra_flags.is_empty() {
                            line.push(',');
                            line.push_str(&rule.extra_flags);
                        }
                        if !rule.note.is_empty() {
                            line.push_str(" # ");
                            line.push_str(&rule.note);
                        }
                        format!(
                            "Matched rule: {line}\nDecision path:\n  (no group resolution involved)\nFinal policy: {group} ({group})"
                        )
                    } else {
                        format!("Decision path:\n  {group} (select) -> HK\nFinal policy: HK")
                    }
                }
                _ => panic!("unexpected command"),
            })
        }
    }
    #[test]
    fn live_and_undo() {
        let f = Fake::setup();
        let mut w = f.workspace();
        for host in ["github.com", "huggingface.co"] {
            let old = w.rules.clone();
            w.upsert_rule(host, RuleType::DomainSuffix, "AI", "");
            assert_eq!(w.commit_with(&old, &f).unwrap()[0].policy_group, "AI");
            let edited = w.rules.clone();
            assert!(w.undo());
            w.commit_with(&edited, &f).unwrap();
            assert_eq!(f.workspace().rules, old);
        }
        assert_eq!(
            fs::read_dir(f.dir.path().join("app/backups"))
                .unwrap()
                .count(),
            4
        );
    }
    #[test]
    fn live_edit_module_rule_adds_flag_and_undo() {
        let f = Fake::setup();
        let mut w = f.workspace();
        let old = w.rules.clone();
        w.update_rule(
            w.rules[0].id,
            RuleType::DomainSuffix,
            "github.com",
            "XFX",
            "extended-matching",
            "域名快捷分流",
        )
        .unwrap();
        w.commit_with(&old, &f).unwrap();
        let module = fs::read_to_string(f.dir.path().join("SurgePilot.sgmodule")).unwrap();
        assert!(module.contains("DOMAIN-SUFFIX,github.com,XFX,extended-matching # 域名快捷分流"));
        let edited = w.rules.clone();
        assert!(w.undo());
        w.commit_with(&edited, &f).unwrap();
        assert_eq!(f.workspace().rules, old);
        let module = fs::read_to_string(f.dir.path().join("SurgePilot.sgmodule")).unwrap();
        assert!(module.contains("DOMAIN-SUFFIX,github.com,XFX\n"));
    }

    #[test]
    fn live_domain_direct_with_note() {
        let f = Fake::setup();
        let mut w = f.workspace();
        let old = w.rules.clone();
        w.upsert_rule("user.tagss14.pro", RuleType::Domain, "DIRECT", "");
        let verified = w.commit_with(&old, &f).unwrap();
        assert_eq!(verified.len(), 1);
        assert_eq!(verified[0].policy_group, "DIRECT");
        assert_eq!(verified[0].matched_rule, "DOMAIN,user.tagss14.pro,DIRECT");
    }

    #[test]
    fn live_domain_suffix_allows_dns_failed_final_short_circuit() {
        struct DnsFailedFake(Fake);
        impl Backend for DnsFailedFake {
            fn run(&self, args: &[&str]) -> Result<String> {
                if let ["rule", "explain", "feishucdn.com"] = args {
                    return Ok(
                        "Matched rule: FINAL,Proxy,dns-failed\n\
Rule source: AI.conf:5\n\
Decision path:\n  Proxy (select) -> HK\n\
Final policy: HK\n\
Notes:\n  Rule evaluating requires DNS lookup for rule: RULE-SET LAN\n  \
DNS lookup for feishucdn.com completed in 270.4ms, error: Empty DNS answer\n  \
DNS lookup failed, use FINAL rule"
                            .into(),
                    );
                }
                self.0.run(args)
            }
        }
        let f = DnsFailedFake(Fake::setup());
        let mut w = f.0.workspace();
        let old = w.rules.clone();
        w.upsert_rule("feishucdn.com", RuleType::DomainSuffix, "DIRECT", "");
        let verified = w.commit_with(&old, &f).unwrap();
        assert!(verified.is_empty());
        assert!(
            fs::read_to_string(f.0.dir.path().join("AI.conf"))
                .unwrap()
                .contains("DOMAIN-SUFFIX,feishucdn.com,DIRECT,extended-matching")
        );
    }

    #[test]
    fn failure_restores_both_files() {
        let f = Fake::setup();
        let mut w = f.workspace();
        let old = w.rules.clone();
        for h in ["github.com", "huggingface.co"] {
            w.upsert_rule(h, RuleType::DomainSuffix, "AI", "");
        }
        f.fail.set(true);
        let err = w.commit_with(&old, &f).unwrap_err();
        assert!(err.contains("已确认原规则"), "{err}");
        assert_eq!(old, f.workspace().rules);
    }
    #[test]
    fn paused_survives_restart() {
        let f = Fake::setup();
        let mut w = f.workspace();
        let old = w.rules.clone();
        w.toggle_rule(1);
        w.commit_with(&old, &f).unwrap();
        let mut w = f.workspace();
        assert!(!w.rules[0].enabled);
        let prev = w.rules.clone();
        w.toggle_rule(1);
        w.commit_with(&prev, &f).unwrap();
        assert_eq!(old, f.workspace().rules);
    }
    #[test]
    fn external_edit_blocks_save() {
        let f = Fake::setup();
        let mut w = f.workspace();
        let old = w.rules.clone();
        w.toggle_rule(1);
        let path = f.dir.path().join("SurgePilot.sgmodule");
        fs::write(&path, "changed").unwrap();
        assert!(w.commit_with(&old, &f).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "changed")
    }
}

#[cfg(test)]
mod detached_tests {
    use super::tests::Fake;
    use super::*;
    fn setup() -> Fake {
        let f = Fake::setup();
        let p = f.dir.path().join("AI.conf");
        let raw = fs::read(&p).unwrap();
        fs::write(
            f.dir.path().join("SurgePilot.dconf"),
            format!("[Rule]\n{}", body(&raw).unwrap()),
        )
        .unwrap();
        fs::write(p, replace(&raw, "#!include SurgePilot.dconf").unwrap()).unwrap();
        f
    }
    #[test]
    fn detached_write_undo_rollback() {
        let f = setup();
        let p = f.dir.path().join("AI.conf");
        let before = fs::read(&p).unwrap();
        let mut w = f.workspace();
        assert!(w.detached());
        let old = w.rules.clone();
        w.upsert_rule("huggingface.co", RuleType::DomainSuffix, "AI", "");
        w.commit_with(&old, &f).unwrap();
        assert_eq!(f.workspace().rules, w.rules);
        let edited = w.rules.clone();
        w.undo();
        w.commit_with(&edited, &f).unwrap();
        assert_eq!(old, f.workspace().rules);
        f.fail.set(true);
        w.upsert_rule("huggingface.co", RuleType::DomainSuffix, "AI", "");
        assert!(
            w.commit_with(&old, &f)
                .unwrap_err()
                .contains("已确认原规则")
        );
        assert_eq!(f.workspace().rules, old);
        assert_eq!(fs::read(p).unwrap(), before);
    }
    #[test]
    fn stale_parent() {
        let f = setup();
        let mut w = f.workspace();
        let old = w.rules.clone();
        w.toggle_rule(1);
        fs::write(f.dir.path().join("AI.conf"), "[Rule]\nFINAL,DIRECT").unwrap();
        assert!(w.commit_with(&old, &f).is_err());
    }
}
