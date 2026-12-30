use super::*;
use crate::surge::backups::create_backup_from_dir;
use crate::surge::group_source::{
    GroupSourceTarget, added_select_group_for_source, replaced_group_source,
};

impl SurgeWorkspace {
    /// Creates a new `select` policy group bound to a subscription (Option A) on either
    /// macOS Surge (`[Proxy Group]`) or Windows mihomo (`proxy-groups:`), with backup,
    /// validation, reload, and automatic rollback on failure.
    pub fn create_subscription_policy_group(
        &mut self,
        group: &str,
        target: &GroupSourceTarget,
        mihomo_provider: Option<&str>,
    ) -> Result<()> {
        if self.draft.as_ref().is_some_and(Draft::is_mihomo) {
            return self.create_mihomo_subscription_group(group, mihomo_provider);
        }
        self.create_surge_subscription_group_with(group, target, &Surge)
    }

    fn create_mihomo_subscription_group(
        &mut self,
        group: &str,
        mihomo_provider: Option<&str>,
    ) -> Result<()> {
        if self.is_draft_mode || self.error.is_some() {
            return Err("草稿或只读模式下不能新建订阅策略组".into());
        }
        let d = self.draft.as_mut().ok_or("缺少配置基线")?;
        let (path, original) = d.main_profile().ok_or("缺少 mihomo 配置文件")?;
        let path = path.to_path_buf();
        let original = original.to_vec();
        let next = mihomo::yaml::append_mihomo_select_group(
            std::str::from_utf8(&original).map_err(|_| "配置编码异常")?,
            group,
            mihomo_provider,
        )?;
        let root = d.path.parent().ok_or("缺少备份目录")?.to_path_buf();
        crate::platform::create_private_dir(&root, true).map_err(io_err)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join(".lock"))
            .map_err(io_err)?;
        lock.try_lock().map_err(|_| "其他窗口正在应用配置")?;

        if fs::read(&path).map_err(io_err)? != original {
            return Err("当前 YAML 配置已被外部修改，请重新打开".into());
        }
        let backups = root.join("backups");
        let _snap = create_backup_from_dir(path.parent().unwrap(), &backups, "新建订阅策略组前")?;

        atomic(&path, next.as_bytes())?;
        if let Err(err) = mihomo::reload_config(&path) {
            let restored = atomic(&path, &original)
                .and_then(|_| mihomo::reload_config(&path));
            if restored.is_err() {
                self.error = Some("恢复未确认，已锁定编辑，请检查备份和 config.yaml".into());
                return Err(format!("新建策略组失败且无法确认恢复：{err}"));
            }
            return Err(format!("mihomo 重载失败，已恢复原配置：{err}"));
        }
        d.mihomo_template = Some(mihomo::yaml::parse_mihomo_rules_template(&next));
        d.sources[0].1 = Some(next.into_bytes());
        Ok(())
    }

    fn create_surge_subscription_group_with(
        &mut self,
        group: &str,
        target: &GroupSourceTarget,
        api: &impl Backend,
    ) -> Result<()> {
        if self.is_draft_mode || self.error.is_some() {
            return Err("草稿或只读模式下不能新建订阅策略组".into());
        }
        let d = self.draft.as_mut().ok_or("缺少主配置基线")?;
        let (path, original) = d.main_profile().ok_or("缺少主配置")?;
        let next = added_select_group_for_source(
            std::str::from_utf8(original).map_err(|_| "配置编码异常")?,
            group,
            target,
        )?;
        let root = d.path.parent().ok_or("缺少备份目录")?;
        crate::platform::create_private_dir(root, true).map_err(io_err)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join(".lock"))
            .map_err(io_err)?;
        lock.try_lock().map_err(|_| "其他窗口正在应用配置")?;
        let verify = |expected: &[u8]| -> Result<()> {
            if api.run(&["profile", "current"])?.trim()
                != format!("Current Profile: {}", self.active_profile_name)
                || !fs::symlink_metadata(path).map_err(io_err)?.is_file()
                || fs::read(path).map_err(io_err)? != expected
            {
                return Err("当前配置已变化，请重新打开".into());
            }
            Ok(())
        };
        verify(original)?;
        let backups = root.join("backups");
        let snap = create_backup_from_dir(path.parent().unwrap(), &backups, "新建订阅策略组前")?;
        if fs::read(backups.join(snap).join(path.file_name().unwrap())).map_err(io_err)? != original
        {
            return Err("备份校验失败，未修改配置".into());
        }
        verify(original)?;
        atomic(path, next.as_bytes())?;
        let apply = || -> Result<()> {
            verify(next.as_bytes())?;
            api.run(&["--check", path.to_str().ok_or("配置路径无效")?])
                .map_err(|_| "新配置校验失败")?;
            verify(next.as_bytes())?;
            api.run(&["reload"]).map_err(|_| "Surge 重载失败")?;
            verify(next.as_bytes())
        };
        if let Err(reason) = apply() {
            let restored = verify(next.as_bytes())
                .and_then(|_| atomic(path, original))
                .and_then(|_| api.run(&["reload"]))
                .and_then(|_| verify(original));
            if restored.is_err() {
                self.error = Some("恢复未确认，已锁定编辑，请检查备份和当前配置".into());
                return Err("新建策略组失败，无法确认恢复结果，请检查备份和当前配置".into());
            }
            return Err(format!("{reason}，已恢复原配置"));
        }
        if let Some((_, bytes)) = &mut d.parent_profile {
            *bytes = next.into_bytes();
        } else {
            d.sources[0].1 = Some(next.into_bytes());
        }
        Ok(())
    }

    /// Switches a `select` policy group's subscription source (`policy-path` / `include-all-proxies`
    /// on Surge, `use: [provider]` / `include-all-proxies` on mihomo) with backup, validation,
    /// reload and automatic rollback on failure.
    pub fn set_policy_group_source(
        &mut self,
        group: &str,
        target: &GroupSourceTarget,
    ) -> Result<()> {
        if self.draft.as_ref().is_some_and(Draft::is_mihomo) {
            return self.set_mihomo_group_source(group, target);
        }
        self.set_group_source_with(group, target, &Surge)
    }

    fn set_mihomo_group_source(
        &mut self,
        group: &str,
        target: &GroupSourceTarget,
    ) -> Result<()> {
        if self.is_draft_mode || self.error.is_some() {
            return Err("草稿或只读模式下不能切换订阅源".into());
        }
        let d = self.draft.as_mut().ok_or("缺少配置基线")?;
        let (path, original) = d.main_profile().ok_or("缺少 mihomo 配置文件")?;
        let path = path.to_path_buf();
        let original = original.to_vec();
        let prov = match target {
            GroupSourceTarget::AllProxies => None,
            GroupSourceTarget::PolicyPath(p) => Some(p.as_str()),
        };
        let next = mihomo::yaml::replace_mihomo_group_source(
            std::str::from_utf8(&original).map_err(|_| "配置编码异常")?,
            group,
            prov,
        )?;
        let root = d.path.parent().ok_or("缺少备份目录")?.to_path_buf();
        crate::platform::create_private_dir(&root, true).map_err(io_err)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join(".lock"))
            .map_err(io_err)?;
        lock.try_lock().map_err(|_| "其他窗口正在应用配置")?;

        if fs::read(&path).map_err(io_err)? != original {
            return Err("当前 YAML 配置已被外部修改，请重新打开".into());
        }
        let backups = root.join("backups");
        let _snap = create_backup_from_dir(path.parent().unwrap(), &backups, "切换策略组订阅源前")?;

        atomic(&path, next.as_bytes())?;
        if let Err(err) = mihomo::reload_config(&path) {
            let restored = atomic(&path, &original).and_then(|_| mihomo::reload_config(&path));
            if restored.is_err() {
                self.error = Some("恢复未确认，已锁定编辑，请检查备份和 config.yaml".into());
                return Err(format!("切换失败且无法确认恢复：{err}"));
            }
            return Err(format!("mihomo 重载失败，已恢复原配置：{err}"));
        }
        d.mihomo_template = Some(mihomo::yaml::parse_mihomo_rules_template(&next));
        d.sources[0].1 = Some(next.into_bytes());
        Ok(())
    }

    fn set_group_source_with(
        &mut self,
        group: &str,
        target: &GroupSourceTarget,
        api: &impl Backend,
    ) -> Result<()> {
        if self.is_draft_mode || self.error.is_some() {
            return Err("草稿或只读模式下不能切换订阅源".into());
        }
        let d = self.draft.as_mut().ok_or("缺少主配置基线")?;
        let (path, original) = d.main_profile().ok_or("缺少主配置")?;
        let next = replaced_group_source(
            std::str::from_utf8(original).map_err(|_| "配置编码异常")?,
            group,
            target,
        )?;
        let root = d.path.parent().ok_or("缺少备份目录")?;
        crate::platform::create_private_dir(root, true).map_err(io_err)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join(".lock"))
            .map_err(io_err)?;
        lock.try_lock().map_err(|_| "其他窗口正在应用配置")?;
        let verify = |expected: &[u8]| -> Result<()> {
            if api.run(&["profile", "current"])?.trim()
                != format!("Current Profile: {}", self.active_profile_name)
                || !fs::symlink_metadata(path).map_err(io_err)?.is_file()
                || fs::read(path).map_err(io_err)? != expected
            {
                return Err("当前配置已变化，请重新打开".into());
            }
            Ok(())
        };
        verify(original)?;
        let backups = root.join("backups");
        let snap = create_backup_from_dir(path.parent().unwrap(), &backups, "切换策略组订阅源前")?;
        if fs::read(backups.join(snap).join(path.file_name().unwrap())).map_err(io_err)? != original
        {
            return Err("备份校验失败，未修改配置".into());
        }
        verify(original)?;
        atomic(path, next.as_bytes())?;
        let apply = || -> Result<()> {
            verify(next.as_bytes())?;
            api.run(&["--check", path.to_str().ok_or("配置路径无效")?])
                .map_err(|_| "新配置校验失败")?;
            verify(next.as_bytes())?;
            api.run(&["reload"]).map_err(|_| "Surge 重载失败")?;
            verify(next.as_bytes())
        };
        if let Err(reason) = apply() {
            let restored = verify(next.as_bytes())
                .and_then(|_| atomic(path, original))
                .and_then(|_| api.run(&["reload"]))
                .and_then(|_| verify(original));
            if restored.is_err() {
                self.error = Some("恢复未确认，已锁定编辑，请检查备份和当前配置".into());
                return Err("切换失败，无法确认恢复结果，请检查备份和当前配置".into());
            }
            return Err(format!("{reason}，已恢复原配置"));
        }
        if let Some((_, bytes)) = &mut d.parent_profile {
            *bytes = next.into_bytes();
        } else {
            d.sources[0].1 = Some(next.into_bytes());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Mock {
        fail_check: Cell<bool>,
        fail_reload: Cell<bool>,
    }
    impl Backend for Mock {
        fn run(&self, args: &[&str]) -> Result<String> {
            match args {
                ["profile", "current"] => Ok("Current Profile: Test".into()),
                ["--check", _] if self.fail_check.replace(false) => Err("bad config".into()),
                ["reload"] if self.fail_reload.replace(false) => Err("offline".into()),
                ["--check", _] | ["reload"] => Ok(String::new()),
                _ => panic!("unexpected command: {args:?}"),
            }
        }
    }

    #[test]
    fn switches_group_source_with_backup_and_rollback() {
        for detached in [true, false] {
            for fail_reload in [true, false] {
                let temp = tempfile::tempdir().unwrap();
                let root = temp.path().join("app");
                let profiles = temp.path().join("Profiles");
                fs::create_dir(&profiles).unwrap();
                let path = profiles.join("Test.conf");
                let rules = if detached {
                    fs::write(profiles.join("SurgePilot.dconf"), "[Rule]\nFINAL,DIRECT\n").unwrap();
                    "#!include SurgePilot.dconf"
                } else {
                    "FINAL,DIRECT"
                };
                let original = format!(
                    "[Proxy Group]\nAds = select, Proxy, include-all-proxies=true\n[Rule]\n{rules}\n"
                );
                fs::write(&path, &original).unwrap();
                let mut w = SurgeWorkspace::from_profile("Test".into(), vec![], &profiles, &root);
                w.is_draft_mode = false;
                let api = Mock {
                    fail_check: Cell::new(false),
                    fail_reload: Cell::new(fail_reload),
                };
                let target = GroupSourceTarget::PolicyPath("XFX.list".into());

                if fail_reload {
                    let err = w.set_group_source_with("Ads", &target, &api).unwrap_err();
                    assert!(err.contains("已恢复"), "unexpected error: {err}");
                    assert_eq!(fs::read_to_string(&path).unwrap(), original);
                    // Original baseline is still intact so a subsequent success works.
                    w.set_group_source_with("Ads", &target, &api).unwrap();
                } else {
                    w.set_group_source_with("Ads", &target, &api).unwrap();
                }

                let expected = original.replace(
                    "Ads = select, Proxy, include-all-proxies=true",
                    "Ads = select, policy-path=XFX.list",
                );
                assert_eq!(fs::read_to_string(&path).unwrap(), expected);
                // Subsequent rule draft save/publish baseline sees updated main profile.
                assert_eq!(
                    w.draft.as_ref().unwrap().main_profile().unwrap().1,
                    expected.as_bytes()
                );
                // Switch back to all-proxies (drops child group reference, keeps include-all-proxies).
                w.set_group_source_with("Ads", &GroupSourceTarget::AllProxies, &api)
                    .unwrap();
                assert_eq!(
                    fs::read_to_string(&path).unwrap(),
                    original.replace("select, Proxy, include-all-proxies=true", "select, include-all-proxies=true")
                );
            }
        }
    }

    #[test]
    fn refuses_draft_mode_and_rolls_back_on_check_failure() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        let profiles = temp.path().join("Profiles");
        fs::create_dir(&profiles).unwrap();
        let path = profiles.join("Test.conf");
        let original = "[Proxy Group]\nAds = select, include-all-proxies=true\n[Rule]\nFINAL,DIRECT\n";
        fs::write(&path, original).unwrap();
        let mut w = SurgeWorkspace::from_profile("Test".into(), vec![], &profiles, &root);
        let api = Mock {
            fail_check: Cell::new(true),
            fail_reload: Cell::new(false),
        };
        let target = GroupSourceTarget::PolicyPath("XFX.list".into());

        assert!(w.set_group_source_with("Ads", &target, &api).is_err());
        w.is_draft_mode = false;
        let err = w.set_group_source_with("Ads", &target, &api).unwrap_err();
        assert!(err.contains("已恢复"));
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn creates_subscription_select_group_with_backup_and_rollback() {
        for detached in [true, false] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().join("app");
            let profiles = temp.path().join("Profiles");
            fs::create_dir(&profiles).unwrap();
            let path = profiles.join("Test.conf");
            let rules = if detached {
                fs::write(profiles.join("SurgePilot.dconf"), "[Rule]\nFINAL,DIRECT\n").unwrap();
                "#!include SurgePilot.dconf"
            } else {
                "FINAL,DIRECT"
            };
            let original = format!(
                "[Proxy Group]\nProxy = select, include-all-proxies=true\n\n[Rule]\n{rules}\n"
            );
            fs::write(&path, &original).unwrap();
            let mut w = SurgeWorkspace::from_profile("Test".into(), vec![], &profiles, &root);
            w.is_draft_mode = false;

            let target = GroupSourceTarget::PolicyPath("https://sub.example.com/list".into());

            // Check failure rolls back cleanly
            let api_fail = Mock {
                fail_check: Cell::new(true),
                fail_reload: Cell::new(false),
            };
            let err = w
                .create_surge_subscription_group_with("机场B", &target, &api_fail)
                .unwrap_err();
            assert!(err.contains("已恢复"));
            assert_eq!(fs::read_to_string(&path).unwrap(), original);

            // Success appends select group cleanly inside [Proxy Group]
            let api_ok = Mock {
                fail_check: Cell::new(false),
                fail_reload: Cell::new(false),
            };
            w.create_surge_subscription_group_with("机场B", &target, &api_ok)
                .unwrap();
            let updated = fs::read_to_string(&path).unwrap();
            assert!(updated.contains("机场B = select, policy-path=https://sub.example.com/list\n"));
            assert!(updated.contains("[Rule]\n"));
            // Duplicate name rejected
            assert!(
                w.create_surge_subscription_group_with("机场B", &target, &api_ok)
                    .is_err()
            );
        }
    }

    #[test]
    fn appends_mihomo_select_group_for_provider_and_fallback() {
        let yaml = "proxy-groups:\n  - name: Proxy\n    type: select\n    proxies:\n      - HK-01\n\nrules:\n  - MATCH,Proxy\n";
        let with_prov =
            mihomo::yaml::append_mihomo_select_group(yaml, "机场B", Some("AirportB")).unwrap();
        assert!(with_prov.contains("  - name: 机场B\n    type: select\n    use:\n      - AirportB\n"));
        assert!(with_prov.contains("rules:\n  - MATCH,Proxy\n"));
        // Reject duplicate group name
        assert!(mihomo::yaml::append_mihomo_select_group(&with_prov, "机场B", Some("AirportB")).is_err());

        // Fallback to include-all-proxies when no provider name exists
        let no_prov = mihomo::yaml::append_mihomo_select_group(&with_prov, "全局节点", None).unwrap();
        assert!(no_prov.contains("  - name: 全局节点\n    type: select\n    include-all-proxies: true\n"));
    }
}
