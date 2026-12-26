use super::*;
use crate::surge::backups::create_backup_from_dir;
use crate::surge::group_source::{GroupSourceTarget, replaced_group_source};
use std::os::unix::fs::DirBuilderExt;

impl SurgeWorkspace {
    /// Switches a `select` policy group's subscription source (`policy-path` or `include-all-proxies`)
    /// with backup, `surge-cli --check` validation, reload and automatic rollback on failure.
    pub fn set_policy_group_source(
        &mut self,
        group: &str,
        target: &GroupSourceTarget,
    ) -> Result<()> {
        self.set_group_source_with(group, target, &Surge)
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
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root)
            .map_err(io_err)?;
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
}
