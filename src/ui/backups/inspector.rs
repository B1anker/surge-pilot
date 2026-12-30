use super::*;

impl SurgePilotApp {
    pub(super) fn render_backup_inspector(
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
                                                        .child(if Self::services(cx).capabilities.is_mihomo {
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
