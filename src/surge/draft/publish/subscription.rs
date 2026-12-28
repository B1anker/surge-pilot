use super::*;
use crate::surge::backups::create_backup_from_dir;

// Keep section order, whitespace, comments and line endings byte-for-byte.
fn replaced_profile(text: &str, old: &str, new: &str) -> Result<String> {
    if text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("#!MANAGED-CONFIG")
    {
        return Err("托管配置不可直接修改".into());
    }
    if !old.starts_with("https://") && !old.starts_with("http://") {
        return Err("只能替换远程订阅".into());
    }
    if new.chars().any(|c| c.is_whitespace() || c.is_control())
        || new.contains(['#', '\\', '…'])
        || !(new.starts_with("https://") || new.starts_with("http://"))
        || !url::Url::parse(new).is_ok_and(|u| u.host_str().is_some())
    {
        return Err("请输入完整的 HTTP 或 HTTPS 订阅链接".into());
    }
    if new == old {
        return Err("新旧订阅链接相同".into());
    }
    let mut proxy = false;
    let mut pos = None;
    let mut offset = 0;
    for raw in text.split_inclusive('\n') {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            proxy = line.eq_ignore_ascii_case("[Proxy]");
        } else if proxy
            && let Some(rest) = line.strip_prefix("#!include")
            && rest.starts_with(char::is_whitespace)
            && let Some(link) = rest.split_whitespace().next()
        {
            if link == new {
                return Err("新链接已在订阅列表中".into());
            }
            if link == old {
                if pos.is_some() {
                    return Err("原链接出现多次，请在主配置中检查".into());
                }
                pos = Some(offset + raw.find(link).unwrap());
            }
        }
        offset += raw.len();
    }
    let start = pos.ok_or("未找到原订阅，请重新读取配置")?;
    let mut next = text.to_owned();
    next.replace_range(start..start + old.len(), new);
    Ok(next)
}

impl SurgeWorkspace {
    pub fn sync_subscription_baseline(&mut self, updated: &Self) {
        self.draft = updated.draft.clone();
        self.groups = updated.groups.clone();
    }

    pub fn replace_subscription(&mut self, old: &str, new: &str) -> Result<()> {
        if self.draft.as_ref().is_some_and(Draft::is_mihomo) {
            return self.replace_subscription_mihomo(old, new);
        }
        self.replace_with(old, new, &Surge)
    }

    fn replace_subscription_mihomo(&mut self, old: &str, new: &str) -> Result<()> {
        if self.is_draft_mode || self.error.is_some() {
            return Err("草稿或只读模式下不能替换订阅".into());
        }
        let d = self.draft.as_mut().ok_or("缺少主配置基线")?;
        let (path, original) = d.main_profile().ok_or("缺少主配置")?;
        let path = path.to_path_buf();
        let original = original.to_vec();
        let next = mihomo::yaml::replace_proxy_provider_url(
            std::str::from_utf8(&original).map_err(|_| "配置编码异常")?,
            old,
            new,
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
        let _snap = create_backup_from_dir(path.parent().unwrap(), &backups, "替换订阅链接前")?;

        atomic(&path, next.as_bytes())?;
        if let Err(err) = mihomo::reload_config(&path) {
            let restored = atomic(&path, &original)
                .and_then(|_| mihomo::reload_config(&path));
            if restored.is_err() {
                self.error = Some("恢复未确认，已锁定编辑，请检查备份和当前配置".into());
                return Err(format!("替换失败且无法确认恢复结果：{err}"));
            }
            return Err(format!("mihomo 重载失败，已恢复原配置：{err}"));
        }
        d.mihomo_template = Some(mihomo::yaml::parse_mihomo_rules_template(&next));
        d.sources[0].1 = Some(next.into_bytes());
        Ok(())
    }

    fn replace_with(&mut self, old: &str, new: &str, api: &impl Backend) -> Result<()> {
        if self.is_draft_mode || self.error.is_some() {
            return Err("草稿或只读模式下不能替换订阅".into());
        }
        let d = self.draft.as_mut().ok_or("缺少主配置基线")?;
        let (path, original) = d.main_profile().ok_or("缺少主配置")?;
        let next = replaced_profile(
            std::str::from_utf8(original).map_err(|_| "配置编码异常")?,
            old,
            new,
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
        let snap = create_backup_from_dir(path.parent().unwrap(), &backups, "替换订阅链接前")?;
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
                return Err("替换失败，无法确认恢复结果，请检查备份和当前配置".into());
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
    const OLD: &str = "https://old.example.com/a?token=abc";
    const NEW: &str = "https://new.example.com/b?token=def";
    #[test]
    fn edits_only_proxy_include_and_preserves_format() {
        let profile =
            format!("[Proxy]\r\n  #!include   {OLD}  # note\r\n[Host]\r\n#!include {OLD}");
        assert_eq!(
            replaced_profile(&profile, OLD, NEW).unwrap(),
            profile.replacen(OLD, NEW, 1)
        );
        for invalid in [
            OLD,
            "file:///tmp/a",
            "https://host/…",
            "https://x\n[Rule]",
            "https://a b",
            "",
        ] {
            assert!(replaced_profile(&profile, OLD, invalid).is_err());
        }
        for link in [OLD, NEW] {
            assert!(
                replaced_profile(&format!("[Proxy]\n#!include {link}\n{profile}"), OLD, NEW)
                    .is_err()
            );
        }
        assert!(replaced_profile(&format!("[Host]\n#!include {OLD}"), OLD, NEW).is_err());
    }

    struct Mock {
        fail: Cell<bool>,
    }
    impl Backend for Mock {
        fn run(&self, args: &[&str]) -> Result<String> {
            match args {
                ["profile", "current"] => Ok("Current Profile: Test".into()),
                ["reload"] if self.fail.replace(false) => Err("offline".into()),
                ["reload"] | ["--check", _] => Ok(String::new()),
                _ => panic!("unexpected command"),
            }
        }
    }
    #[test]
    fn backs_up_rolls_back_and_refreshes_baseline() {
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
            let original = format!("[Proxy]\n#!include {OLD}\n[Rule]\n{rules}\n");
            fs::write(&path, &original).unwrap();
            let mut w = SurgeWorkspace::from_profile("Test".into(), vec![], &profiles, &root);
            let api = Mock {
                fail: Cell::new(true),
            };
            assert!(w.replace_with(OLD, NEW, &api).is_err());
            w.is_draft_mode = false;
            assert!(
                w.replace_with(OLD, NEW, &api)
                    .unwrap_err()
                    .contains("已恢复")
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), original);
            let snapshot = fs::read_dir(root.join("backups"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path();
            assert_eq!(
                fs::read_to_string(snapshot.join("Test.conf")).unwrap(),
                original
            );
            w.replace_with(OLD, NEW, &api).unwrap();
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                original.replace(OLD, NEW)
            );
            w.replace_with(NEW, OLD, &api).unwrap();
            fs::write(&path, "external edit").unwrap();
            assert!(w.replace_with(OLD, NEW, &api).is_err());
            assert_eq!(fs::read_to_string(path).unwrap(), "external edit");
        }
    }
}
