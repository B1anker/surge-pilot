use super::style::{Palette, animated_panel, breathing_dot, card, color_dot, spinning_icon};
use super::*;
use crate::surge::{
    BackupEntry, BackupInspection, BackupKind, DiffFileStatus, DiffLineKind,
    diff_backup_against_live, format_bytes, now_unix_secs, open_in_editor,
    read_backup_file_preview, reveal_in_finder,
};
use std::path::PathBuf;

const PRUNE_KEEP_AUTO: usize = 10;

mod draft_strip;
mod inspector;
mod table;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackupFilterTab {
    All,
    Manual,
    RulesAuto,
    HostAuto,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackupInspectorTab {
    Diff,
    Files,
}

pub(super) struct Panel {
    pub tab: BackupFilterTab,
    pub query: Entity<InputState>,
    pub note_input: Entity<InputState>,
    pub note_composer_open: bool,
    pub selected_name: Option<String>,
    pub select_seq: u64,
    pub inspector_open: bool,
    pub inspector_tab: BackupInspectorTab,
    pub selected_file_name: Option<String>,
    pub privacy_mode: bool,
    pub confirm_restore: bool,
    pub confirm_delete: bool,
    pub confirm_prune: bool,
    pub restoring: bool,
    pub session_changes_open: bool,
    // Render-safe caches so painting never blocks on disk I/O
    cached_diff_name: Option<String>,
    cached_diff_masked: bool,
    cached_diff: Option<BackupInspection>,
    cached_file_path: Option<PathBuf>,
    cached_file_masked: bool,
    cached_file_preview: Option<Result<(Vec<String>, usize), String>>,
    _note_sub: Subscription,
}

impl Panel {
    pub fn new(
        initial_backups: &[BackupEntry],
        active_profile_name: &str,
        window: &mut Window,
        cx: &mut Context<SurgePilotApp>,
    ) -> (Self, Subscription) {
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索快照备注、类型或日期…"));
        let note_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入快照备注（可选，例如：调整 AI 分流规则前）")
        });
        let sub_q = cx.subscribe_in(&query, window, |_app, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        });
        let sub_note = cx.subscribe_in(
            &note_input,
            window,
            |app, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    app.submit_noted_backup(window, cx);
                }
            },
        );

        let selected_name = initial_backups.first().map(|b| b.name.clone());
        let selected_file_name = initial_backups
            .first()
            .and_then(|b| b.files.iter().find(|f| !f.is_dir))
            .map(|f| f.name.clone());

        let mut panel = Self {
            tab: BackupFilterTab::All,
            query,
            note_input,
            note_composer_open: false,
            selected_name,
            select_seq: 1,
            inspector_open: true,
            inspector_tab: BackupInspectorTab::Diff,
            selected_file_name,
            privacy_mode: true,
            confirm_restore: false,
            confirm_delete: false,
            confirm_prune: false,
            restoring: false,
            session_changes_open: false,
            cached_diff_name: None,
            cached_diff_masked: true,
            cached_diff: None,
            cached_file_path: None,
            cached_file_masked: true,
            cached_file_preview: None,
            _note_sub: sub_note,
        };

        if let Some(first) = initial_backups.first() {
            panel.ensure_diff_loaded(first, active_profile_name);
        }
        (panel, sub_q)
    }

    pub(super) fn invalidate_caches(&mut self) {
        self.cached_diff_name = None;
        self.cached_diff = None;
        self.cached_file_path = None;
        self.cached_file_preview = None;
    }

    pub(super) fn ensure_diff_loaded(&mut self, backup: &BackupEntry, active_profile_name: &str) {
        if self.cached_diff_name.as_deref() == Some(backup.name.as_str())
            && self.cached_diff_masked == self.privacy_mode
            && self.cached_diff.is_some()
        {
            return;
        }
        self.cached_diff_name = Some(backup.name.clone());
        self.cached_diff_masked = self.privacy_mode;
        self.cached_diff = Some(diff_backup_against_live(
            backup,
            active_profile_name,
            self.privacy_mode,
        ));
    }

    pub(super) fn ensure_file_preview_loaded(&mut self, backup: &BackupEntry) {
        let target = self
            .selected_file_name
            .as_deref()
            .and_then(|n| backup.files.iter().find(|f| !f.is_dir && f.name == n))
            .or_else(|| backup.files.iter().find(|f| !f.is_dir));
        let Some(file) = target else {
            self.cached_file_path = None;
            self.cached_file_preview = None;
            return;
        };
        if self.selected_file_name.as_deref() != Some(file.name.as_str()) {
            self.selected_file_name = Some(file.name.clone());
        }
        if self.cached_file_path.as_deref() == Some(file.path.as_path())
            && self.cached_file_masked == self.privacy_mode
            && self.cached_file_preview.is_some()
        {
            return;
        }
        self.cached_file_path = Some(file.path.clone());
        self.cached_file_masked = self.privacy_mode;
        self.cached_file_preview =
            Some(read_backup_file_preview(&file.path, self.privacy_mode, 160));
    }
}

impl SurgePilotApp {
    pub(super) fn current_selected_backup(&self) -> Option<&BackupEntry> {
        if let Some(name) = self.backups_panel.selected_name.as_deref() {
            if let Some(found) = self.backups.iter().find(|b| b.name == name) {
                return Some(found);
            }
        }
        self.backups.first()
    }

    pub(super) fn select_backup(&mut self, name: String, cx: &mut Context<Self>) {
        if self.backups_panel.selected_name.as_deref() != Some(name.as_str()) {
            self.backups_panel.selected_name = Some(name.clone());
            self.backups_panel.select_seq = self.backups_panel.select_seq.wrapping_add(1);
            self.backups_panel.confirm_restore = false;
            self.backups_panel.confirm_delete = false;
            self.backups_panel.selected_file_name = None;
        }
        self.backups_panel.inspector_open = true;
        if let Some(entry) = self.backups.iter().find(|b| b.name == name).cloned() {
            let profile = self.workspace.active_profile_name.clone();
            self.backups_panel.ensure_diff_loaded(&entry, &profile);
            if self.backups_panel.inspector_tab == BackupInspectorTab::Files {
                self.backups_panel.ensure_file_preview_loaded(&entry);
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_backups_privacy(&mut self, cx: &mut Context<Self>) {
        self.backups_panel.privacy_mode = !self.backups_panel.privacy_mode;
        self.backups_panel.invalidate_caches();
        if let Some(sel) = self.current_selected_backup().cloned() {
            let profile = self.workspace.active_profile_name.clone();
            self.backups_panel.ensure_diff_loaded(&sel, &profile);
            if self.backups_panel.inspector_tab == BackupInspectorTab::Files {
                self.backups_panel.ensure_file_preview_loaded(&sel);
            }
        }
        cx.notify();
    }

    pub(super) fn create_backup_with_optional_note(&mut self, note: &str, cx: &mut Context<Self>) {
        let backups_port = Self::services(cx).backups;
        match backups_port.create_backup(note) {
            Ok(name) => {
                self.backups = backups_port.list_backups();
                self.backups_panel.invalidate_caches();
                self.backups_panel.confirm_prune = false;
                self.select_backup(name.clone(), cx);
                let msg = if note.trim().is_empty() {
                    format!("已创建全量快照：{name}")
                } else {
                    format!("已创建快照「{}」", note.trim())
                };
                self.set_status(msg, false, cx);
            }
            Err(e) => {
                self.set_status(format!("创建备份失败: {e}"), true, cx);
            }
        }
    }

    pub(super) fn submit_noted_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let note = self
            .backups_panel
            .note_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        self.backups_panel.note_composer_open = false;
        self.backups_panel
            .note_input
            .update(cx, |inp, cx| inp.set_value("", window, cx));
        self.create_backup_with_optional_note(&note, cx);
    }

    fn copy_backup_path(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(b) = self.backups.iter().find(|x| x.name == name).cloned() else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(b.path.display().to_string()));
        self.set_status(format!("已复制快照路径（{}）", b.display_title), false, cx);
    }

    fn reveal_backup_in_finder(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(b) = self.backups.iter().find(|x| x.name == name).cloned() else {
            return;
        };
        match reveal_in_finder(&b.path) {
            Ok(()) => self.set_status(
                format!(
                    "已在 {} 中打开 {}",
                    crate::platform::file_manager_name(),
                    b.display_title
                ),
                false,
                cx,
            ),
            Err(e) => self.set_status(e, true, cx),
        }
    }

    fn open_backup_file_in_editor(&mut self, path: PathBuf, label: String, cx: &mut Context<Self>) {
        match open_in_editor(&path) {
            Ok(()) => self.set_status(format!("已用默认编辑器打开 {label}"), false, cx),
            Err(e) => self.set_status(e, true, cx),
        }
    }

    fn delete_selected_backup(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.backups.iter().find(|b| b.name == name).cloned() else {
            return;
        };
        let backups_port = Self::services(cx).backups;
        match backups_port.delete_backup(&entry) {
            Ok(()) => {
                self.backups = backups_port.list_backups();
                self.backups_panel.confirm_delete = false;
                self.backups_panel.confirm_restore = false;
                self.backups_panel.invalidate_caches();
                if self.backups_panel.selected_name.as_deref() == Some(name) {
                    self.backups_panel.selected_name = self.backups.first().map(|b| b.name.clone());
                }
                if let Some(next) = self.current_selected_backup().cloned() {
                    let profile = self.workspace.active_profile_name.clone();
                    self.backups_panel.ensure_diff_loaded(&next, &profile);
                }
                self.set_status(format!("已删除快照「{}」", entry.display_title), false, cx);
            }
            Err(e) => {
                self.backups_panel.confirm_delete = false;
                self.set_status(e, true, cx);
            }
        }
    }

    fn prune_auto_backups_now(&mut self, cx: &mut Context<Self>) {
        self.backups_panel.confirm_prune = false;
        let backups_port = Self::services(cx).backups;
        match backups_port.prune_auto_backups(PRUNE_KEEP_AUTO) {
            Ok(removed) => {
                self.backups = backups_port.list_backups();
                self.backups_panel.invalidate_caches();
                if let Some(sel) = self.current_selected_backup().cloned() {
                    let profile = self.workspace.active_profile_name.clone();
                    self.backups_panel.ensure_diff_loaded(&sel, &profile);
                }
                self.set_status(
                    format!(
                        "已清理 {removed} 份旧自动备份，保留最近 {PRUNE_KEEP_AUTO} 份与全部手动快照"
                    ),
                    false,
                    cx,
                );
            }
            Err(e) => self.set_status(e, true, cx),
        }
    }

    fn restore_selected_backup(&mut self, name: String, cx: &mut Context<Self>) {
        if self.backups_panel.restoring || self.busy {
            return;
        }
        let Some(entry) = self.backups.iter().find(|b| b.name == name).cloned() else {
            return;
        };
        self.backups_panel.restoring = true;
        self.backups_panel.confirm_restore = false;
        cx.notify();

        let profile = self.workspace.active_profile_name.clone();
        let entry_bg = entry.clone();
        let backups_port = Self::services(cx).backups;
        let task = cx.background_executor().spawn(async move {
            let res = backups_port.restore_backup(&entry_bg, &profile);
            let backups = backups_port.list_backups();
            let ws = if res.is_ok() {
                Some(SurgeWorkspace::load())
            } else {
                None
            };
            (res, backups, ws)
        });

        cx.spawn(async move |this, cx| {
            let (res, backups, new_ws) = task.await;
            let _ = this.update(cx, |app, cx| {
                app.backups_panel.restoring = false;
                app.backups = backups;
                match res {
                    Ok(summary) => {
                        if let Some(ws) = new_ws {
                            app.workspace = ws;
                            app.saved = app.workspace.clone();
                            app.rebuild_render_caches();
                        }
                        app.dns.reload_from_disk();
                        app.backups_panel.invalidate_caches();
                        if let Some(sel) = app.current_selected_backup().cloned() {
                            let prof = app.workspace.active_profile_name.clone();
                            app.backups_panel.ensure_diff_loaded(&sel, &prof);
                        }
                        let reload_txt = if summary.reloaded_surge {
                            format!("并已重载 {}", Self::services(cx).capabilities.backend_name)
                        } else {
                            "（离线未重载）".to_string()
                        };
                        app.set_status(
                            format!(
                                "已还原 {} 个文件{} · 原状态已保护至 {}",
                                summary.restored_files.len(),
                                reload_txt,
                                summary.safety_backup_name
                            ),
                            false,
                            cx,
                        );
                    }
                    Err(e) => {
                        app.set_status(format!("还原失败：{e}"), true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn render_changes_and_backups_view(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let now_ts = now_unix_secs();

        let pending = self.pending_changes();
        let session_changes = self.workspace.compute_changes();

        let query_raw = self.backups_panel.query.read(cx).value().trim().to_string();
        let query_lower = query_raw.to_lowercase();

        let manual_cnt = self
            .backups
            .iter()
            .filter(|b| {
                matches!(
                    b.kind,
                    BackupKind::Manual | BackupKind::Named | BackupKind::PreRestore
                )
            })
            .count();
        let rules_cnt = self
            .backups
            .iter()
            .filter(|b| b.kind == BackupKind::RulesAuto)
            .count();
        let host_cnt = self
            .backups
            .iter()
            .filter(|b| b.kind == BackupKind::HostAuto)
            .count();
        let auto_cnt = rules_cnt + host_cnt;
        let total_bytes: u64 = self.backups.iter().map(|b| b.total_size_bytes).sum();

        let filtered: Vec<&BackupEntry> = self
            .backups
            .iter()
            .filter(|b| match self.backups_panel.tab {
                BackupFilterTab::All => true,
                BackupFilterTab::Manual => matches!(
                    b.kind,
                    BackupKind::Manual | BackupKind::Named | BackupKind::PreRestore
                ),
                BackupFilterTab::RulesAuto => b.kind == BackupKind::RulesAuto,
                BackupFilterTab::HostAuto => b.kind == BackupKind::HostAuto,
            })
            .filter(|b| {
                if query_lower.is_empty() {
                    return true;
                }
                b.display_title.to_lowercase().contains(&query_lower)
                    || b.name.to_lowercase().contains(&query_lower)
                    || b.created_at_full.to_lowercase().contains(&query_lower)
                    || b.kind.label().to_lowercase().contains(&query_lower)
                    || b.note.to_lowercase().contains(&query_lower)
            })
            .collect();

        let selected = self
            .backups_panel
            .selected_name
            .as_deref()
            .and_then(|n| self.backups.iter().find(|b| b.name == n))
            .or_else(|| filtered.first().copied())
            .or_else(|| self.backups.first());

        let top_strip = self.render_status_and_draft_strip(
            p,
            &pending,
            &session_changes,
            total_bytes,
            manual_cnt,
            rules_cnt,
            host_cnt,
            cx,
        );
        let master = self.render_backups_table(
            p,
            now_ts,
            &filtered,
            manual_cnt,
            rules_cnt,
            host_cnt,
            auto_cnt,
            &query_raw,
            selected.map(|b| b.name.as_str()),
            cx,
        );
        let inspector = if self.backups_panel.inspector_open {
            selected.map(|b| {
                self.render_backup_inspector(p, now_ts, b, cx)
                    .into_any_element()
            })
        } else {
            None
        };

        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .p_4()
            .gap_3()
            .overflow_hidden()
            .child(top_strip)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap_3()
                    .items_stretch()
                    .child(master)
                    .children(inspector),
            )
    }
}


fn kind_visual(kind: BackupKind, p: Palette) -> (IconName, Hsla) {
    match kind {
        BackupKind::Manual => (IconName::Star, p.accent),
        BackupKind::RulesAuto => (IconName::Network, p.violet),
        BackupKind::HostAuto => (IconName::HardDrive, p.teal),
        BackupKind::PreRestore => (IconName::Undo2, p.warning),
        BackupKind::Named => (IconName::GalleryVerticalEnd, p.info),
    }
}
