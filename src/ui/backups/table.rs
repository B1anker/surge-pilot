use super::*;

impl SurgePilotApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_backups_table(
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

}
