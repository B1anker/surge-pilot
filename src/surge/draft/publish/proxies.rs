use super::*;
use crate::surge::backups::create_backup_from_dir;
use crate::surge::proxies::{
    LocalProxyEdit, LocalProxyNode, delete_local_proxy_in_text, parse_local_proxies,
    promote_group_member_in_text, upsert_local_proxy_in_text,
};

impl SurgeWorkspace {
    /// Returns all local static proxy entries written directly in the main profile's
    /// `[Proxy]` section (Surge) or `proxies:` section (mihomo).
    pub fn local_proxy_nodes(&self) -> Vec<LocalProxyNode> {
        let Some(d) = self.draft.as_ref() else {
            return Vec::new();
        };
        let Some((_, bytes)) = d.main_profile() else {
            return Vec::new();
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Vec::new();
        };
        if d.is_mihomo() {
            mihomo::yaml::parse_mihomo_local_proxies(text)
        } else {
            parse_local_proxies(text)
        }
    }

    /// Creates or updates a local static proxy entry with lock, backup, validation,
    /// reload, and automatic rollback on failure (supports both Surge and mihomo).
    pub fn save_local_proxy(
        &mut self,
        old_name: Option<&str>,
        edit: &LocalProxyEdit,
    ) -> Result<()> {
        if self.draft.as_ref().is_some_and(Draft::is_mihomo) {
            return self.apply_mihomo_profile_transform("修改本地静态节点前", |text| {
                mihomo::yaml::upsert_mihomo_local_proxy(text, old_name, edit)
            });
        }
        self.apply_main_profile_transform(
            "修改本地静态节点前",
            |text| upsert_local_proxy_in_text(text, old_name, edit),
            &Surge,
        )
    }

    /// Deletes a local static proxy entry with backup, validation, and rollback.
    pub fn delete_local_proxy(&mut self, name: &str) -> Result<()> {
        if self.draft.as_ref().is_some_and(Draft::is_mihomo) {
            return self.apply_mihomo_profile_transform("删除本地静态节点前", |text| {
                mihomo::yaml::delete_mihomo_local_proxy(text, name)
            });
        }
        self.apply_main_profile_transform(
            "删除本地静态节点前",
            |text| delete_local_proxy_in_text(text, name),
            &Surge,
        )
    }

    /// Promotes a member to the top priority slot of a `fallback` (or explicit) policy group.
    pub fn promote_policy_group_member(
        &mut self,
        group_name: &str,
        member_name: &str,
    ) -> Result<()> {
        if self.draft.as_ref().is_some_and(Draft::is_mihomo) {
            return self.apply_mihomo_profile_transform("调整策略组优先级前", |text| {
                mihomo::yaml::promote_mihomo_group_member(text, group_name, member_name)
            });
        }
        self.apply_main_profile_transform(
            "调整策略组优先级前",
            |text| promote_group_member_in_text(text, group_name, member_name),
            &Surge,
        )
    }

    fn apply_mihomo_profile_transform(
        &mut self,
        backup_note: &str,
        transform: impl FnOnce(&str) -> Result<String>,
    ) -> Result<()> {
        if self.is_draft_mode || self.error.is_some() {
            return Err("草稿或只读模式下不能直接修改主配置".into());
        }
        let d = self.draft.as_mut().ok_or("缺少配置基线")?;
        let (path, original) = d.main_profile().ok_or("缺少 mihomo 配置文件")?;
        let path = path.to_path_buf();
        let original = original.to_vec();
        let original_text = std::str::from_utf8(&original).map_err(|_| "配置编码异常")?;
        let next = transform(original_text)?;
        if next.as_bytes() == original.as_slice() {
            return Ok(());
        }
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
        let _snap = create_backup_from_dir(path.parent().unwrap(), &backups, backup_note)?;

        atomic(&path, next.as_bytes())?;
        if let Err(err) = mihomo::reload_config(&path) {
            let restored = atomic(&path, &original).and_then(|_| mihomo::reload_config(&path));
            if restored.is_err() {
                self.error = Some("恢复未确认，已锁定编辑，请检查备份和 config.yaml".into());
                return Err(format!("保存失败且无法确认恢复：{err}"));
            }
            return Err(format!("mihomo 重载失败，已恢复原配置：{err}"));
        }
        d.mihomo_template = Some(mihomo::yaml::parse_mihomo_rules_template(&next));
        d.sources[0].1 = Some(next.into_bytes());
        Ok(())
    }

    fn apply_main_profile_transform(
        &mut self,
        backup_note: &str,
        transform: impl FnOnce(&str) -> Result<String>,
        api: &impl Backend,
    ) -> Result<()> {
        if self.is_draft_mode || self.error.is_some() {
            return Err("草稿或只读模式下不能直接修改主配置".into());
        }
        let d = self.draft.as_mut().ok_or("缺少主配置基线")?;
        let (path, original) = d.main_profile().ok_or("缺少主配置")?;
        let original_text = std::str::from_utf8(original).map_err(|_| "配置编码异常")?;
        let next = transform(original_text)?;
        if next.as_bytes() == original {
            return Ok(());
        }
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
        let snap = create_backup_from_dir(path.parent().unwrap(), &backups, backup_note)?;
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
                return Err("保存失败，无法确认恢复结果，请检查备份和当前配置".into());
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
    }
    impl Backend for Mock {
        fn run(&self, args: &[&str]) -> Result<String> {
            match args {
                ["profile", "current"] => Ok("Current Profile: Test".into()),
                ["--check", _] if self.fail_check.replace(false) => Err("bad config".into()),
                ["--check", _] | ["reload"] => Ok(String::new()),
                _ => panic!("unexpected command: {args:?}"),
            }
        }
    }

    #[test]
    fn saves_local_proxy_and_rolls_back_on_check_failure() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        let profiles = temp.path().join("Profiles");
        fs::create_dir_all(&profiles).unwrap();
        let initial = "\
[General]
[Proxy]
DNS Relay US = ss, 183.134.24.58, 13301, password=abc
DNS Relay HK = ss, 183.134.24.3, 12022, password=abc
[Proxy Group]
DNS Relay = fallback, \"DNS Relay US\", \"DNS Relay HK\"
[Rule]
FINAL,DIRECT
";
        fs::write(profiles.join("Test.conf"), initial).unwrap();
        let mut ws = SurgeWorkspace::from_profile("Test".into(), vec![], &profiles, &root);
        ws.is_draft_mode = false;
        assert_eq!(ws.local_proxy_nodes().len(), 2);

        let api = Mock {
            fail_check: Cell::new(true),
        };
        let err = ws
            .apply_main_profile_transform(
                "test",
                |t| {
                    upsert_local_proxy_in_text(
                        t,
                        Some("DNS Relay US"),
                        &LocalProxyEdit {
                            name: "DNS Relay US".into(),
                            protocol: "ss".into(),
                            server: "183.134.24.58".into(),
                            port: 13006,
                            params: None,
                        },
                    )
                },
                &api,
            )
            .unwrap_err();
        assert!(err.contains("已恢复原配置"), "{err}");
        assert_eq!(fs::read_to_string(profiles.join("Test.conf")).unwrap(), initial);

        // Retry with check passing.
        ws.apply_main_profile_transform(
            "test",
            |t| {
                upsert_local_proxy_in_text(
                    t,
                    Some("DNS Relay US"),
                    &LocalProxyEdit {
                        name: "DNS Relay US".into(),
                        protocol: "ss".into(),
                        server: "183.134.24.58".into(),
                        port: 13006,
                        params: None,
                    },
                )
            },
            &api,
        )
        .unwrap();
        assert_eq!(ws.local_proxy_nodes()[0].port, 13006);
    }
}
