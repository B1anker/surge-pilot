use super::*;

impl SurgePilotApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_status_and_draft_strip(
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
                            .when(
                                Self::services(cx).capabilities.supports_core_lifecycle,
                                |el| {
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

}
