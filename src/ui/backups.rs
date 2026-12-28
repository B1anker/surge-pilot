use super::style::{Palette, animated_panel, breathing_dot, card, color_dot, spinning_icon};
use super::*;
use crate::surge::{
    BackupEntry, BackupInspection, BackupKind, DiffFileStatus, DiffLineKind,
    create_surge_backup_with_note, delete_backup, diff_backup_against_live, format_bytes,
    list_backups, now_unix_secs, open_in_editor, prune_old_auto_backups, read_backup_file_preview,
    restore_backup_to_live, reveal_in_finder,
};
use std::path::PathBuf;

const PRUNE_KEEP_AUTO: usize = 10;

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
        match create_surge_backup_with_note(note) {
            Ok(name) => {
                self.backups = list_backups();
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
        match delete_backup(&entry) {
            Ok(()) => {
                self.backups = list_backups();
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
        match prune_old_auto_backups(PRUNE_KEEP_AUTO) {
            Ok(removed) => {
                self.backups = list_backups();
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
        let task = cx.background_executor().spawn(async move {
            let res = restore_backup_to_live(&entry_bg, &profile);
            let backups = list_backups();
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
                            "并已重载 Surge"
                        } else {
                            "（离线未重载）"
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

    #[allow(clippy::too_many_arguments)]
    fn render_status_and_draft_strip(
        &self,
        p: Palette,
        pending: &[ChangeItem],
        session_changes: &[ChangeItem],
        total_bytes: u64,
        manual_cnt: usize,
        rules_cnt: usize,
        host_cnt: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mono = cx.theme().mono_font_family.clone();
        let has_pending = !pending.is_empty();
        let is_draft_only = self.workspace.is_draft_mode;

        let render_change_chips = |items: &[ChangeItem]| -> Vec<AnyElement> {
            items
                .iter()
                .take(8)
                .map(|c| {
                    let (tag, col, desc) = match c {
                        ChangeItem::Added { value, group } => {
                            ("+", p.success, format!("{value} → {group}"))
                        }
                        ChangeItem::Modified { value, from, to } => {
                            ("~", p.warning, format!("{value}: {from}→{to}"))
                        }
                        ChangeItem::Removed { value, group } => {
                            ("-", p.danger, format!("{value} ({group})"))
                        }
                        ChangeItem::Toggled { value, enabled } => {
                            (if *enabled { "开" } else { "停" }, p.accent, value.clone())
                        }
                        ChangeItem::Updated { value, detail } => {
                            ("*", p.violet, format!("{value}: {detail}"))
                        }
                    };
                    h_flex()
                        .px_2()
                        .py_0p5()
                        .rounded_md()
                        .bg(col.opacity(0.11))
                        .border_1()
                        .border_color(col.opacity(0.26))
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .text_color(col)
                                .child(tag),
                        )
                        .child(div().text_color(p.fg).child(desc))
                        .into_any_element()
                })
                .collect()
        };

        let pending_chips = if has_pending {
            render_change_chips(pending)
        } else {
            Vec::new()
        };
        let session_chips =
            if self.backups_panel.session_changes_open && !session_changes.is_empty() {
                render_change_chips(session_changes)
            } else {
                Vec::new()
            };

        card(p)
            .when(has_pending, |el| el.border_color(p.warning.opacity(0.45)))
            .px_4()
            .py_2p5()
            .flex()
            .flex_col()
            .gap_2()
            // Compact Primary Summary Row
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .flex_wrap()
                            .child(if has_pending {
                                color_dot(p.warning, px(7.)).into_any_element()
                            } else {
                                breathing_dot("bk-sync-dot", px(6.), p.success).into_any_element()
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child(if has_pending {
                                        if is_draft_only {
                                            format!("待保存草稿 {} 处", pending.len())
                                        } else {
                                            format!("待发布变更 {} 处（尚未写入 Surge）", pending.len())
                                        }
                                    } else {
                                        "工作区与 Surge 已同步".to_string()
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .child(format!(
                                        "· 共 {} 份快照 ({}) · 手动 {manual_cnt} · 规则 {rules_cnt} · Host {host_cnt}",
                                        self.backups.len(),
                                        format_bytes(total_bytes)
                                    )),
                            )
                            .when(!session_changes.is_empty(), |el| {
                                el.child(
                                    div()
                                        .id("bk-toggle-session-diff")
                                        .test_support()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(p.accent_soft)
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.accent)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.backups_panel.session_changes_open =
                                                !this.backups_panel.session_changes_open;
                                            cx.notify();
                                        }))
                                        .child(format!("本次会话 {} 处变更", session_changes.len())),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .when(has_pending && !self.busy, |el| {
                                el.child(
                                    div()
                                        .id("chg-discard-all")
                                        .test_support()
                                        .px_2p5()
                                        .py_1()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface)
                                        .text_xs()
                                        .text_color(p.fg_secondary)
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(p.danger.opacity(0.10))
                                                .text_color(p.danger)
                                                .border_color(p.danger.opacity(0.4))
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.discard_staged_changes(window, cx);
                                        }))
                                        .child("放弃变更"),
                                )
                                .child(
                                    div()
                                        .id("chg-publish-all")
                                        .test_support()
                                        .px_2p5()
                                        .py_1()
                                        .rounded_lg()
                                        .bg(p.primary_bg())
                                        .text_color(p.accent_fg)
                                        .shadow(p.accent_shadows())
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(p.primary_bg_hover()))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.publish_staged_changes(cx);
                                        }))
                                        .child(if is_draft_only {
                                            "保存草稿 ⌘S"
                                        } else {
                                            "发布变更 ⌘S"
                                        }),
                                )
                            })
                            .child(
                                h_flex()
                                    .id("bk-open-note-composer")
                                    .test_support()
                                    .px_2()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if self.backups_panel.note_composer_open {
                                        p.accent
                                    } else {
                                        p.border_strong
                                    })
                                    .bg(if self.backups_panel.note_composer_open {
                                        p.accent_soft
                                    } else {
                                        p.surface
                                    })
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(if self.backups_panel.note_composer_open {
                                        p.accent
                                    } else {
                                        p.fg_secondary
                                    })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.backups_panel.note_composer_open =
                                            !this.backups_panel.note_composer_open;
                                        if this.backups_panel.note_composer_open {
                                            let h = this
                                                .backups_panel
                                                .note_input
                                                .read(cx)
                                                .focus_handle(cx);
                                            window.focus(&h, cx);
                                        }
                                        cx.notify();
                                    }))
                                    .child(Icon::new(IconName::Plus).size(px(11.)))
                                    .child("带备注快照"),
                            )
                            .child(
                                div()
                                    .id("toggle-src-code")
                                    .test_support()
                                    .px_2()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if self.show_source_code {
                                        p.accent
                                    } else {
                                        p.border_strong
                                    })
                                    .bg(if self.show_source_code {
                                        p.accent_soft
                                    } else {
                                        p.surface
                                    })
                                    .text_xs()
                                    .text_color(if self.show_source_code {
                                        p.accent
                                    } else {
                                        p.fg_secondary
                                    })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_source_code = !this.show_source_code;
                                        cx.notify();
                                    }))
                                    .child(if self.show_source_code {
                                        "收起 [Rule]"
                                    } else {
                                        "当前 [Rule]"
                                    }),
                            )
                            .child(
                                h_flex()
                                    .id("copy-rules-btn")
                                    .test_support()
                                    .px_2()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface)
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(p.fg_secondary)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.copy_rules(cx);
                                    }))
                                    .child(
                                        Icon::new(IconName::Copy)
                                            .size(px(11.))
                                            .text_color(p.fg_muted),
                                    )
                                    .child("复制 [Rule]"),
                            )
                            .child(
                                h_flex()
                                    .id("bk-open-import-btn")
                                    .test_support()
                                    .px_2()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface)
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(p.fg_secondary)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_import_picker(cx);
                                    }))
                                    .child(
                                        Icon::new(IconName::FolderOpen)
                                            .size(px(11.))
                                            .text_color(p.fg_muted),
                                    )
                                    .child("导入配置"),
                            )
                            .when(crate::surge::is_mihomo_backend(), |el| {
                                el.child(
                                    h_flex()
                                        .id("bk-open-mihomo-core-btn")
                                        .test_support()
                                        .px_2()
                                        .py_1()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface)
                                        .items_center()
                                        .gap_1()
                                        .text_xs()
                                        .text_color(p.fg_secondary)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_mihomo_core_modal(window, cx);
                                        }))
                                        .child("mihomo 内核"),
                                )
                            })
                            .child(
                                h_flex()
                                    .id("bk-open-export-modal")
                                    .test_support()
                                    .px_2()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface)
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(p.fg_secondary)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_export_modal(cx);
                                    }))
                                    .child(
                                        Icon::new(IconName::ExternalLink)
                                            .size(px(11.))
                                            .text_color(p.fg_muted),
                                    )
                                    .child("导出配置"),
                            ),
                    ),
            )
            // Inline Noted Snapshot Composer (when opened)
            .when(self.backups_panel.note_composer_open, |el| {
                el.child(animated_panel(
                    "bk-note-composer",
                    h_flex()
                        .w_full()
                        .pt_2()
                        .border_t_1()
                        .border_color(p.border)
                        .items_center()
                        .gap_2()
                        .child(
                            h_flex()
                                .flex_1()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.accent.opacity(0.5))
                                .bg(p.surface_subtle)
                                .items_center()
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Input::new(&self.backups_panel.note_input)
                                            .appearance(false),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .id("bk-submit-noted")
                                .test_support()
                                .px_3()
                                .py_1p5()
                                .rounded_lg()
                                .bg(p.primary_bg())
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.accent_fg)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.primary_bg_hover()))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_noted_backup(window, cx);
                                }))
                                .child("立即创建"),
                        )
                        .child(
                            div()
                                .id("bk-cancel-noted")
                                .test_support()
                                .px_2p5()
                                .py_1p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(p.surface)
                                .text_xs()
                                .text_color(p.fg_muted)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.backups_panel.note_composer_open = false;
                                    cx.notify();
                                }))
                                .child("取消"),
                        ),
                ))
            })
            // Pending staged changes chips (only when non-empty!)
            .when(!pending_chips.is_empty(), |el| {
                el.child(
                    h_flex()
                        .w_full()
                        .pt_2()
                        .border_t_1()
                        .border_color(p.border)
                        .flex_wrap()
                        .gap_1p5()
                        .children(pending_chips)
                        .when(pending.len() > 8, |e| {
                            e.child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .child(format!("+{} 处更多", pending.len() - 8)),
                            )
                        }),
                )
            })
            // Session changes chips (when expanded)
            .when(!session_chips.is_empty(), |el| {
                el.child(
                    h_flex()
                        .w_full()
                        .pt_2()
                        .border_t_1()
                        .border_color(p.border)
                        .flex_wrap()
                        .gap_1p5()
                        .children(session_chips),
                )
            })
            // Optional Current [Rule] preview
            .when(self.show_source_code, |el| {
                el.child(animated_panel(
                    "changes-src-preview",
                    div().w_full().child(
                        div()
                            .id("bk-current-rule-scroll")
                            .w_full()
                            .max_h(px(190.))
                            .p_3()
                            .rounded_lg()
                            .border_1()
                            .border_color(p.border)
                            .bg(p.canvas)
                            .overflow_y_scrollbar()
                            .child(
                                div()
                                    .font_family(mono)
                                    .text_xs()
                                    .line_height(relative(1.55))
                                    .text_color(p.fg_secondary)
                                    .child(self.workspace.render_rules(self.backups_panel.privacy_mode)),
                            ),
                    ),
                ))
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn render_backups_table(
        &self,
        p: Palette,
        now_ts: u64,
        filtered: &[&BackupEntry],
        manual_cnt: usize,
        rules_cnt: usize,
        host_cnt: usize,
        auto_cnt: usize,
        query_raw: &str,
        selected_name: Option<&str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let prunable = auto_cnt.saturating_sub(PRUNE_KEEP_AUTO);
        let tab_items: [(BackupFilterTab, &str, usize, &str); 4] = [
            (
                BackupFilterTab::All,
                "全部快照",
                self.backups.len(),
                "bk-tab-all",
            ),
            (
                BackupFilterTab::Manual,
                "手动 / 命名",
                manual_cnt,
                "bk-tab-manual",
            ),
            (
                BackupFilterTab::RulesAuto,
                "规则自动",
                rules_cnt,
                "bk-tab-rules",
            ),
            (
                BackupFilterTab::HostAuto,
                "Host 自动",
                host_cnt,
                "bk-tab-host",
            ),
        ];

        let tabs: Vec<_> = tab_items
            .into_iter()
            .map(|(tab, label, count, id)| {
                let active = self.backups_panel.tab == tab;
                h_flex()
                    .id(id)
                    .test_support()
                    .px_2p5()
                    .py_1()
                    .rounded_lg()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .cursor_pointer()
                    .when(active, |el| {
                        el.bg(p.surface)
                            .text_color(p.fg)
                            .font_weight(FontWeight::SEMIBOLD)
                            .shadow(p.card_shadows())
                    })
                    .when(!active, |el| {
                        el.text_color(p.fg_muted)
                            .hover(move |s| s.text_color(p.fg).bg(p.surface.opacity(0.6)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.backups_panel.tab = tab;
                        cx.notify();
                    }))
                    .child(label)
                    .child(
                        div()
                            .px_1p5()
                            .rounded_full()
                            .bg(if active {
                                p.accent_soft
                            } else {
                                p.canvas.opacity(0.85)
                            })
                            .text_color(if active { p.accent } else { p.fg_muted })
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!("{count}")),
                    )
            })
            .collect();

        let rows: Vec<AnyElement> = if filtered.is_empty() {
            vec![
                v_flex()
                    .w_full()
                    .py_10()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(40.))
                            .h(px(40.))
                            .rounded_full()
                            .bg(p.surface_subtle)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::GalleryVerticalEnd)
                                    .size(px(18.))
                                    .text_color(p.fg_muted),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg)
                            .child(if query_raw.is_empty() {
                                "当前分类下暂无备份快照"
                            } else {
                                "没有匹配的配置快照"
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child("点击右上角「创建快照备份」可随时保存完整 Profiles 快照"),
                    )
                    .into_any_element(),
            ]
        } else {
            filtered
                .iter()
                .enumerate()
                .map(|(idx, b)| {
                    self.render_backup_row(
                        p,
                        now_ts,
                        idx,
                        b,
                        selected_name == Some(b.name.as_str()),
                        cx,
                    )
                    .into_any_element()
                })
                .collect()
        };

        let shown_bytes: u64 = filtered.iter().map(|b| b.total_size_bytes).sum();

        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_2p5()
            // Controls row: Tabs + Prune + Reopen Inspector
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .p_0p5()
                            .rounded_xl()
                            .bg(p.surface_subtle)
                            .border_1()
                            .border_color(p.border)
                            .gap_0p5()
                            .children(tabs),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .when(prunable > 0 && !self.backups_panel.confirm_prune, |el| {
                                el.child(
                                    h_flex()
                                        .id("bk-prune-trigger")
                                        .test_support()
                                        .h(px(30.))
                                        .px_2p5()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface)
                                        .items_center()
                                        .gap_1()
                                        .text_xs()
                                        .text_color(p.fg_secondary)
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(p.warning.opacity(0.10))
                                                .border_color(p.warning.opacity(0.5))
                                                .text_color(p.warning)
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.backups_panel.confirm_prune = true;
                                            cx.notify();
                                        }))
                                        .child(
                                            Icon::new(IconName::Delete)
                                                .size(px(12.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(format!("清理 {prunable} 份旧自动备份")),
                                )
                            })
                            .when(prunable > 0 && self.backups_panel.confirm_prune, |el| {
                                el.child(
                                    h_flex()
                                        .h(px(30.))
                                        .px_2()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(p.danger.opacity(0.45))
                                        .bg(p.danger.opacity(0.10))
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .child(
                                            div()
                                                .text_color(p.danger)
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(format!("清理 {prunable} 份（留最近 {PRUNE_KEEP_AUTO} 份）?")),
                                        )
                                        .child(
                                            div()
                                                .id("bk-prune-confirm")
                                                .test_support()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .bg(p.danger)
                                                .text_color(p.accent_fg)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.prune_auto_backups_now(cx);
                                                }))
                                                .child("确认"),
                                        )
                                        .child(
                                            div()
                                                .id("bk-prune-cancel")
                                                .test_support()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_md()
                                                .text_color(p.fg_muted)
                                                .cursor_pointer()
                                                .hover(move |s| s.text_color(p.fg))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.backups_panel.confirm_prune = false;
                                                    cx.notify();
                                                }))
                                                .child("取消"),
                                        ),
                                )
                            })
                            .when(!self.backups_panel.inspector_open, |el| {
                                el.child(
                                    h_flex()
                                        .id("bk-open-inspector")
                                        .test_support()
                                        .h(px(30.))
                                        .px_2p5()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface)
                                        .items_center()
                                        .gap_1()
                                        .text_xs()
                                        .text_color(p.fg)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.backups_panel.inspector_open = true;
                                            if let Some(sel) = this.current_selected_backup().cloned() {
                                                let prof = this.workspace.active_profile_name.clone();
                                                this.backups_panel.ensure_diff_loaded(&sel, &prof);
                                            }
                                            cx.notify();
                                        }))
                                        .child(
                                            Icon::new(IconName::PanelRightOpen)
                                                .size(px(13.))
                                                .text_color(p.accent),
                                        )
                                        .child("详情"),
                                )
                            }),
                    ),
            )
            // Table Card
            .child(
                card(p)
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_3p5()
                            .py_2()
                            .gap_2()
                            .bg(p.surface_subtle)
                            .border_b_1()
                            .border_color(p.border)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_muted)
                            .child(div().flex_1().min_w_0().child("快照与时间"))
                            .child(div().w(px(74.)).flex_shrink_0().child("类型"))
                            .child(div().w(px(116.)).flex_shrink_0().child("内容摘要"))
                            .child(div().w(px(62.)).flex_shrink_0().text_right().child("体积"))
                            .child(div().w(px(52.)).flex_shrink_0().text_right().child("时间"))
                            .child(div().w(px(52.)).flex_shrink_0().text_right().child("操作")),
                    )
                    .child(
                        div()
                            .id("bk-table-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(v_flex().w_full().flex_shrink_0().children(rows)),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_3p5()
                            .py_2()
                            .bg(p.surface_subtle)
                            .border_t_1()
                            .border_color(p.border)
                            .justify_between()
                            .items_center()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child(format!(
                                "共 {} 份快照 · 占用 {} · 按时间倒序",
                                filtered.len(),
                                format_bytes(shown_bytes)
                            ))
                            .child("点击行查看与当前配置的 Diff 及安全还原"),
                    ),
            )
    }

    fn render_backup_row(
        &self,
        p: Palette,
        now_ts: u64,
        idx: usize,
        b: &BackupEntry,
        is_selected: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (icon, col) = kind_visual(b.kind, p);
        let name_sel = b.name.clone();
        let name_finder = b.name.clone();
        let name_copy = b.name.clone();

        // Short human date-time without seconds (`12-19 00:19`) for clean scannability
        let short_dt = b
            .created_at_full
            .get(5..16)
            .unwrap_or(&b.created_at_full)
            .to_string();

        h_flex()
            .id(SharedString::from(format!("bk-row-{idx}")))
            .test_support()
            .w_full()
            .flex_shrink_0()
            .px_3p5()
            .py_1p5()
            .gap_2()
            .items_center()
            .relative()
            .cursor_pointer()
            .when(idx > 0, |el| el.border_t_1().border_color(p.border))
            .when(is_selected, |el| el.bg(p.row_selected))
            .when(!is_selected, |el| el.hover(move |s| s.bg(p.surface_hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_backup(name_sel.clone(), cx);
            }))
            .when(is_selected, |el| {
                el.child(
                    div()
                        .w(px(3.))
                        .h(px(28.))
                        .rounded_full()
                        .bg(p.accent)
                        .absolute()
                        .left(px(3.)),
                )
            })
            // Col 1: Icon + Human Title + Timestamp & Short ID
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(26.))
                            .h(px(26.))
                            .rounded_lg()
                            .bg(col.opacity(0.12))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(Icon::new(icon).size(px(13.)).text_color(col)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(b.display_title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .flex_shrink_0()
                                            .child(short_dt),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .truncate()
                                    .child(b.name.clone()),
                            ),
                    ),
            )
            // Col 2: Kind badge
            .child(
                h_flex().w(px(74.)).flex_shrink_0().child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded_md()
                        .bg(col.opacity(0.12))
                        .border_1()
                        .border_color(col.opacity(0.24))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(col)
                        .truncate()
                        .child(b.kind.label()),
                ),
            )
            // Col 3: Content summary
            .child(
                div()
                    .w(px(116.))
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(p.fg_secondary)
                    .truncate()
                    .child(b.content_summary()),
            )
            // Col 4: Size
            .child(
                div()
                    .w(px(62.))
                    .flex_shrink_0()
                    .text_right()
                    .text_xs()
                    .text_color(p.fg_muted)
                    .child(format_bytes(b.total_size_bytes)),
            )
            // Col 5: Relative time
            .child(
                div()
                    .w(px(52.))
                    .flex_shrink_0()
                    .text_right()
                    .text_xs()
                    .text_color(p.fg_muted)
                    .child(b.relative_time_label(now_ts)),
            )
            // Col 6: Quick actions (Finder + Copy path)
            .child(
                h_flex()
                    .w(px(52.))
                    .flex_shrink_0()
                    .justify_end()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("bk-row-finder-{idx}")))
                            .test_support()
                            .w(px(24.))
                            .h(px(24.))
                            .rounded_md()
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.reveal_backup_in_finder(&name_finder, cx);
                            }))
                            .child(
                                Icon::new(IconName::FolderOpen)
                                    .size(px(12.))
                                    .text_color(p.fg_secondary),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("bk-row-copy-{idx}")))
                            .test_support()
                            .w(px(24.))
                            .h(px(24.))
                            .rounded_md()
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.copy_backup_path(&name_copy, cx);
                            }))
                            .child(
                                Icon::new(IconName::Copy)
                                    .size(px(12.))
                                    .text_color(p.fg_secondary),
                            ),
                    ),
            )
    }

    fn render_backup_inspector(
        &self,
        p: Palette,
        now_ts: u64,
        b: &BackupEntry,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mono = cx.theme().mono_font_family.clone();
        let (_, col) = kind_visual(b.kind, p);
        let diff = if self.backups_panel.cached_diff_name.as_deref() == Some(b.name.as_str()) {
            self.backups_panel.cached_diff.as_ref()
        } else {
            None
        };

        let is_diff_tab = self.backups_panel.inspector_tab == BackupInspectorTab::Diff;
        let name_restore = b.name.clone();
        let name_finder = b.name.clone();
        let name_copy = b.name.clone();
        let name_del = b.name.clone();

        let diff_badge = match diff {
            Some(d) if d.changed_files == 0 => ("完全一致".to_string(), p.success),
            Some(d) => (
                format!("+{} / -{}", d.total_added, d.total_removed),
                p.warning,
            ),
            None => ("对比".to_string(), p.fg_muted),
        };

        let body_section: AnyElement = if is_diff_tab {
            self.render_inspector_diff_tab(p, diff, &mono)
        } else {
            self.render_inspector_files_tab(p, b, &mono, cx)
        };

        div()
            .w(px(348.))
            .flex_shrink_0()
            .h_full()
            .child(animated_panel(
                SharedString::from(format!("bk-insp-{}", self.backups_panel.select_seq)),
                card(p)
                    .h_full()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    // Header
                    .child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_3p5()
                            .py_2p5()
                            .justify_between()
                            .items_start()
                            .gap_2()
                            .bg(p.surface_subtle)
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(p.fg)
                                                    .truncate()
                                                    .child(b.display_title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .bg(col.opacity(0.12))
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(col)
                                                    .flex_shrink_0()
                                                    .child(b.kind.label()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .truncate()
                                            .child(format!(
                                                "{} ({}) · {}",
                                                b.created_at_full,
                                                b.relative_time_label(now_ts),
                                                format_bytes(b.total_size_bytes)
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .id("bk-close-inspector")
                                    .test_support()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border)
                                    .bg(p.surface)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.backups_panel.inspector_open = false;
                                        cx.notify();
                                    }))
                                    .child(
                                        Icon::new(IconName::ChevronRight)
                                            .size(px(13.))
                                            .text_color(p.fg_muted),
                                    ),
                            ),
                    )
                    // Actions + Sub-Tabs + Scrollable Content
                    .child(
                        div()
                            .id("bk-inspector-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(
                                v_flex()
                                    .w_full()
                                    .flex_shrink_0()
                                    .p_3()
                                    .gap_2p5()
                                    // Primary Restore Action (with 2-step safety confirmation!)
                                    .when(!self.backups_panel.confirm_restore, |el| {
                                        el.child(
                                            h_flex()
                                                .id("bk-restore-trigger")
                                                .test_support()
                                                .w_full()
                                                .py_2()
                                                .rounded_lg()
                                                .bg(p.primary_bg())
                                                .shadow(p.accent_shadows())
                                                .justify_center()
                                                .items_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.accent_fg)
                                                .cursor_pointer()
                                                .hover(move |s| s.bg(p.primary_bg_hover()))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if !this.backups_panel.restoring {
                                                        this.backups_panel.confirm_restore = true;
                                                        this.backups_panel.confirm_delete = false;
                                                        cx.notify();
                                                    }
                                                }))
                                                .when(self.backups_panel.restoring, |e| {
                                                    e.child(spinning_icon(
                                                        "bk-restore-spin",
                                                        px(13.),
                                                        p.accent_fg,
                                                    ))
                                                })
                                                .when(!self.backups_panel.restoring, |e| {
                                                    e.child(
                                                        Icon::new(IconName::Undo2)
                                                            .size(px(13.))
                                                            .text_color(p.accent_fg),
                                                    )
                                                })
                                                .child(if self.backups_panel.restoring {
                                                    "正在备份并安全还原…"
                                                } else {
                                                    "还原此快照到线上"
                                                }),
                                        )
                                    })
                                    .when(self.backups_panel.confirm_restore, |el| {
                                        el.child(animated_panel(
                                            "bk-restore-confirm-box",
                                            v_flex()
                                                .w_full()
                                                .p_2p5()
                                                .gap_2()
                                                .rounded_lg()
                                                .bg(p.warning.opacity(0.11))
                                                .border_1()
                                                .border_color(p.warning.opacity(0.38))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(p.warning)
                                                        .whitespace_normal()
                                                        .child(if crate::surge::is_mihomo_backend() {
                                                            "还原前会自动备份当前配置到 PreRestore 快照，并经 mihomo API 校验重载；重载失败会自动回滚。"
                                                        } else {
                                                            "还原前会自动备份当前配置到 PreRestore 快照，并经 surge-cli 校验重载；校验失败会自动回滚。"
                                                        }),
                                                )
                                                .child(
                                                    h_flex()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .id("bk-restore-confirm")
                                                                .test_support()
                                                                .flex_1()
                                                                .py_1p5()
                                                                .rounded_md()
                                                                .bg(p.warning)
                                                                .text_center()
                                                                .text_xs()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(p.accent_fg)
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.restore_selected_backup(
                                                                            name_restore.clone(),
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child("确认还原"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("bk-restore-cancel")
                                                                .test_support()
                                                                .px_3()
                                                                .py_1p5()
                                                                .rounded_md()
                                                                .border_1()
                                                                .border_color(p.border_strong)
                                                                .bg(p.surface)
                                                                .text_xs()
                                                                .text_color(p.fg_secondary)
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    |this, _, _, cx| {
                                                                        this.backups_panel
                                                                            .confirm_restore = false;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child("取消"),
                                                        ),
                                                ),
                                        ))
                                    })
                                    // Secondary actions row: Finder / Copy / Delete
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .gap_1p5()
                                            .child(
                                                h_flex()
                                                    .id("bk-insp-finder")
                                                    .test_support()
                                                    .flex_1()
                                                    .py_1p5()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(p.border_strong)
                                                    .bg(p.surface)
                                                    .justify_center()
                                                    .items_center()
                                                    .gap_1()
                                                    .text_xs()
                                                    .text_color(p.fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.bg(p.surface_hover).border_color(p.accent)
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.reveal_backup_in_finder(&name_finder, cx);
                                                    }))
                                                    .child(
                                                        Icon::new(IconName::FolderOpen)
                                                            .size(px(12.))
                                                            .text_color(p.fg_muted),
                                                    )
                                                    .child(crate::platform::file_manager_name()),
                                            )
                                            .child(
                                                h_flex()
                                                    .id("bk-insp-copy")
                                                    .test_support()
                                                    .flex_1()
                                                    .py_1p5()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(p.border_strong)
                                                    .bg(p.surface)
                                                    .justify_center()
                                                    .items_center()
                                                    .gap_1()
                                                    .text_xs()
                                                    .text_color(p.fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.bg(p.surface_hover).border_color(p.accent)
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.copy_backup_path(&name_copy, cx);
                                                    }))
                                                    .child(
                                                        Icon::new(IconName::Copy)
                                                            .size(px(12.))
                                                            .text_color(p.fg_muted),
                                                    )
                                                    .child("复制路径"),
                                            )
                                            .when(b.is_managed_dir, |el| {
                                                el.child(
                                                    h_flex()
                                                        .id("bk-insp-delete")
                                                        .test_support()
                                                        .px_2p5()
                                                        .py_1p5()
                                                        .rounded_lg()
                                                        .border_1()
                                                        .border_color(if self.backups_panel.confirm_delete {
                                                            p.danger
                                                        } else {
                                                            p.border_strong
                                                        })
                                                        .bg(if self.backups_panel.confirm_delete {
                                                            p.danger.opacity(0.12)
                                                        } else {
                                                            p.surface
                                                        })
                                                        .justify_center()
                                                        .items_center()
                                                        .gap_1()
                                                        .text_xs()
                                                        .text_color(if self.backups_panel.confirm_delete {
                                                            p.danger
                                                        } else {
                                                            p.fg_secondary
                                                        })
                                                        .cursor_pointer()
                                                        .hover(move |s| {
                                                            s.bg(p.danger.opacity(0.10))
                                                                .border_color(p.danger)
                                                                .text_color(p.danger)
                                                        })
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.backups_panel.confirm_delete =
                                                                !this.backups_panel.confirm_delete;
                                                            this.backups_panel.confirm_restore = false;
                                                            cx.notify();
                                                        }))
                                                        .child(
                                                            Icon::new(IconName::Delete)
                                                                .size(px(12.)),
                                                        )
                                                        .child("删除"),
                                                )
                                            }),
                                    )
                                    .when(self.backups_panel.confirm_delete, |el| {
                                        el.child(
                                            h_flex()
                                                .w_full()
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded_lg()
                                                .bg(p.danger.opacity(0.10))
                                                .border_1()
                                                .border_color(p.danger.opacity(0.35))
                                                .justify_between()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(p.danger)
                                                        .child("永久删除此快照目录？"),
                                                )
                                                .child(
                                                    h_flex()
                                                        .gap_1p5()
                                                        .child(
                                                            div()
                                                                .id("bk-delete-confirm")
                                                                .test_support()
                                                                .px_2()
                                                                .py_0p5()
                                                                .rounded_md()
                                                                .bg(p.danger)
                                                                .text_xs()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(p.accent_fg)
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.delete_selected_backup(
                                                                            &name_del, cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child("确认删除"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("bk-delete-cancel")
                                                                .test_support()
                                                                .px_1p5()
                                                                .py_0p5()
                                                                .rounded_md()
                                                                .text_xs()
                                                                .text_color(p.fg_muted)
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    |this, _, _, cx| {
                                                                        this.backups_panel
                                                                            .confirm_delete = false;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child("取消"),
                                                        ),
                                                ),
                                        )
                                    })
                                    // Inspector Sub-Tabs: Diff vs Files
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .p_0p5()
                                            .rounded_lg()
                                            .bg(p.surface_subtle)
                                            .border_1()
                                            .border_color(p.border)
                                            .gap_0p5()
                                            .child(
                                                h_flex()
                                                    .id("bk-insp-tab-diff")
                                                    .test_support()
                                                    .flex_1()
                                                    .py_1()
                                                    .rounded_md()
                                                    .justify_center()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .text_xs()
                                                    .cursor_pointer()
                                                    .when(is_diff_tab, |el| {
                                                        el.bg(p.surface)
                                                            .text_color(p.fg)
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .shadow(p.card_shadows())
                                                    })
                                                    .when(!is_diff_tab, |el| {
                                                        el.text_color(p.fg_muted)
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.backups_panel.inspector_tab =
                                                            BackupInspectorTab::Diff;
                                                        if let Some(sel) =
                                                            this.current_selected_backup().cloned()
                                                        {
                                                            let prof = this
                                                                .workspace
                                                                .active_profile_name
                                                                .clone();
                                                            this.backups_panel
                                                                .ensure_diff_loaded(&sel, &prof);
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child("对比当前")
                                                    .child(
                                                        div()
                                                            .px_1p5()
                                                            .rounded_full()
                                                            .bg(diff_badge.1.opacity(0.14))
                                                            .text_color(diff_badge.1)
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .child(diff_badge.0),
                                                    ),
                                            )
                                            .child(
                                                h_flex()
                                                    .id("bk-insp-tab-files")
                                                    .test_support()
                                                    .flex_1()
                                                    .py_1()
                                                    .rounded_md()
                                                    .justify_center()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .text_xs()
                                                    .cursor_pointer()
                                                    .when(!is_diff_tab, |el| {
                                                        el.bg(p.surface)
                                                            .text_color(p.fg)
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .shadow(p.card_shadows())
                                                    })
                                                    .when(is_diff_tab, |el| {
                                                        el.text_color(p.fg_muted)
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.backups_panel.inspector_tab =
                                                            BackupInspectorTab::Files;
                                                        if let Some(sel) =
                                                            this.current_selected_backup().cloned()
                                                        {
                                                            this.backups_panel
                                                                .ensure_file_preview_loaded(&sel);
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child("文件内容")
                                                    .child(
                                                        div()
                                                            .px_1p5()
                                                            .rounded_full()
                                                            .bg(p.canvas.opacity(0.85))
                                                            .text_color(p.fg_muted)
                                                            .child(format!("{}", b.file_count)),
                                                    ),
                                            ),
                                    )
                                    // Tab Content
                                    .child(body_section)
                                    // Metadata Footer
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .pt_2()
                                            .border_t_1()
                                            .border_color(p.border)
                                            .gap_0p5()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .child(format!("目录：{}", b.name))
                                            .child(format!(
                                                "内容：{} · 体积 {}",
                                                b.content_summary(),
                                                format_bytes(b.total_size_bytes)
                                            )),
                                    ),
                            ),
                    ),
            ))
    }

    fn render_inspector_diff_tab(
        &self,
        p: Palette,
        diff: Option<&BackupInspection>,
        mono: &SharedString,
    ) -> AnyElement {
        let Some(diff) = diff else {
            return div()
                .w_full()
                .p_3()
                .rounded_lg()
                .bg(p.surface_subtle)
                .text_xs()
                .text_color(p.fg_muted)
                .child("选择快照后自动对比当前配置…")
                .into_any_element();
        };

        if diff.files.is_empty() {
            return div()
                .w_full()
                .p_3()
                .rounded_lg()
                .bg(p.surface_subtle)
                .text_xs()
                .text_color(p.fg_muted)
                .child("该快照中没有可对比的文本配置文件")
                .into_any_element();
        }

        if diff.changed_files == 0 {
            let file_names: Vec<String> = diff.files.iter().map(|f| f.file_name.clone()).collect();
            return v_flex()
                .w_full()
                .p_3p5()
                .gap_2()
                .rounded_lg()
                .bg(p.success.opacity(0.09))
                .border_1()
                .border_color(p.success.opacity(0.28))
                .items_center()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Icon::new(IconName::CircleCheck)
                                .size(px(15.))
                                .text_color(p.success),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.success)
                                .child("与当前 Surge 线上配置完全一致"),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .whitespace_normal()
                        .child(format!("已比对：{}", file_names.join(" · "))),
                )
                .into_any_element();
        }

        let blocks: Vec<AnyElement> = diff
            .files
            .iter()
            .map(|fd| {
                if fd.status == DiffFileStatus::Identical {
                    return h_flex()
                        .w_full()
                        .px_2p5()
                        .py_1p5()
                        .rounded_lg()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_secondary)
                                .truncate()
                                .child(fd.file_name.clone()),
                        )
                        .child(div().text_xs().text_color(p.success).child("无差异"))
                        .into_any_element();
                }

                let diff_rows: Vec<AnyElement> = fd
                    .lines
                    .iter()
                    .take(120)
                    .map(|l| {
                        let (prefix, bg, fg) = match l.kind {
                            DiffLineKind::Added => ("+", p.success.opacity(0.13), p.success),
                            DiffLineKind::Removed => ("-", p.danger.opacity(0.13), p.danger),
                            DiffLineKind::Context => (" ", hsla(0., 0., 0., 0.), p.fg_muted),
                        };
                        h_flex()
                            .w_full()
                            .px_1p5()
                            .py(px(1.))
                            .gap_1p5()
                            .rounded_sm()
                            .bg(bg)
                            .child(
                                div()
                                    .w(px(10.))
                                    .flex_shrink_0()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(fg)
                                    .child(prefix),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(if l.kind == DiffLineKind::Context {
                                        p.fg_muted
                                    } else {
                                        p.fg
                                    })
                                    .child(l.text.clone()),
                            )
                            .into_any_element()
                    })
                    .collect();

                v_flex()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.canvas)
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .w_full()
                            .px_2p5()
                            .py_1p5()
                            .bg(p.surface_subtle)
                            .border_b_1()
                            .border_color(p.border)
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .truncate()
                                    .child(fd.file_name.clone()),
                            )
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(fd.added > 0, |e| {
                                        e.child(
                                            div()
                                                .text_color(p.success)
                                                .child(format!("+{}", fd.added)),
                                        )
                                    })
                                    .when(fd.removed > 0, |e| {
                                        e.child(
                                            div()
                                                .text_color(p.danger)
                                                .child(format!("-{}", fd.removed)),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .p_1p5()
                            .gap_0p5()
                            .font_family(mono.clone())
                            .text_xs()
                            .children(diff_rows),
                    )
                    .into_any_element()
            })
            .collect();

        v_flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(p.fg_muted)
                    .child("绿色 + 为还原后恢复，红色 - 为还原后移除"),
            )
            .children(blocks)
            .into_any_element()
    }

    fn render_inspector_files_tab(
        &self,
        p: Palette,
        b: &BackupEntry,
        mono: &SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_file = self
            .backups_panel
            .selected_file_name
            .as_deref()
            .and_then(|n| b.files.iter().find(|f| !f.is_dir && f.name == n))
            .or_else(|| b.files.iter().find(|f| !f.is_dir));

        let file_pills: Vec<AnyElement> = b
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let is_sel = selected_file.is_some_and(|s| s.name == f.name);
                let fname = f.name.clone();
                let b_clone = b.clone();
                h_flex()
                    .id(SharedString::from(format!("bk-file-pill-{i}")))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .when(!f.is_dir, |el| el.cursor_pointer())
                    .when(is_sel, |el| {
                        el.bg(p.accent_soft)
                            .border_color(p.accent.opacity(0.6))
                            .text_color(p.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!is_sel, |el| {
                        el.bg(p.surface_subtle)
                            .border_color(p.border)
                            .text_color(if f.is_dir { p.fg_muted } else { p.fg_secondary })
                            .when(!f.is_dir, |e| {
                                e.hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                            })
                    })
                    .when(!f.is_dir, |el| {
                        el.on_click(cx.listener(move |this, _, _, cx| {
                            this.backups_panel.selected_file_name = Some(fname.clone());
                            this.backups_panel.ensure_file_preview_loaded(&b_clone);
                            cx.notify();
                        }))
                    })
                    .child(
                        Icon::new(if f.is_dir {
                            IconName::Folder
                        } else {
                            IconName::FileText
                        })
                        .size(px(11.))
                        .text_color(if is_sel {
                            p.accent
                        } else {
                            p.fg_muted
                        }),
                    )
                    .child(f.name.clone())
                    .child(
                        div()
                            .text_color(p.fg_muted)
                            .child(format_bytes(f.size_bytes)),
                    )
                    .into_any_element()
            })
            .collect();

        let preview_box: AnyElement =
            match (&selected_file, &self.backups_panel.cached_file_preview) {
                (Some(f), Some(Ok((lines, total)))) => {
                    let open_path = f.path.clone();
                    let open_label = f.name.clone();
                    let code_rows: Vec<AnyElement> = lines
                        .iter()
                        .enumerate()
                        .map(|(idx, line)| {
                            let trimmed = line.trim_start();
                            let col = if trimmed.starts_with('[') && trimmed.ends_with(']') {
                                p.accent
                            } else if trimmed.starts_with('#') {
                                p.fg_muted
                            } else {
                                p.fg_secondary
                            };
                            h_flex()
                                .w_full()
                                .gap_2()
                                .child(
                                    div()
                                        .w(px(22.))
                                        .flex_shrink_0()
                                        .text_right()
                                        .text_color(p.fg_muted.opacity(0.5))
                                        .child(format!("{}", idx + 1)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(col)
                                        .child(line.clone()),
                                )
                                .into_any_element()
                        })
                        .collect();

                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.fg_muted)
                                        .child(format!("{} · 共 {total} 行", f.name)),
                                )
                                .child(
                                    h_flex()
                                        .id("bk-file-open-editor")
                                        .test_support()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface)
                                        .items_center()
                                        .gap_1()
                                        .text_xs()
                                        .text_color(p.fg_secondary)
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(p.surface_hover).border_color(p.accent)
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_backup_file_in_editor(
                                                open_path.clone(),
                                                open_label.clone(),
                                                cx,
                                            );
                                        }))
                                        .child(
                                            Icon::new(IconName::ExternalLink)
                                                .size(px(11.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child("编辑器打开"),
                                ),
                        )
                        .child(
                            div()
                                .id("bk-file-preview-scroll")
                                .w_full()
                                .max_h(px(280.))
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border)
                                .bg(p.canvas)
                                .overflow_y_scrollbar()
                                .child(
                                    v_flex()
                                        .w_full()
                                        .flex_shrink_0()
                                        .p_2()
                                        .gap_0p5()
                                        .font_family(mono.clone())
                                        .text_xs()
                                        .children(code_rows),
                                ),
                        )
                        .into_any_element()
                }
                (_, Some(Err(e))) => div()
                    .w_full()
                    .p_3()
                    .rounded_lg()
                    .bg(p.surface_subtle)
                    .text_xs()
                    .text_color(p.fg_muted)
                    .child(e.clone())
                    .into_any_element(),
                _ => div()
                    .w_full()
                    .p_3()
                    .rounded_lg()
                    .bg(p.surface_subtle)
                    .text_xs()
                    .text_color(p.fg_muted)
                    .child("点击上方文件查看备份内容")
                    .into_any_element(),
            };

        v_flex()
            .w_full()
            .gap_2()
            .child(h_flex().flex_wrap().gap_1().children(file_pills))
            .child(preview_box)
            .into_any_element()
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
