use super::*;

impl SurgePilotApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_resource_table(
        &self,
        p: Palette,
        now_ts: u64,
        filtered: &[&ExternalResource],
        proxy_total: usize,
        ruleset_total: usize,
        query_raw: &str,
        selected_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let total_all = self.external_resources.len();
        let tab_items: [(ResourceTab, &str, usize, &str); 3] = [
            (ResourceTab::All, "全部", total_all, "subs-tab-all"),
            (
                ResourceTab::ProxySources,
                "机场与节点源",
                proxy_total,
                "subs-tab-proxy",
            ),
            (
                ResourceTab::RuleSets,
                "外部规则集",
                ruleset_total,
                "subs-tab-ruleset",
            ),
        ];

        let tabs: Vec<_> = tab_items
            .into_iter()
            .map(|(tab, label, count, id)| {
                let active = self.subs.tab == tab;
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
                        this.subs.tab = tab;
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
                                Icon::new(IconName::RefreshCw)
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
                                "当前分类下暂无外部资源"
                            } else {
                                "没有匹配的订阅或规则集"
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child("尝试切换分类标签或清空筛选关键词"),
                    )
                    .into_any_element(),
            ]
        } else {
            filtered
                .iter()
                .enumerate()
                .map(|(idx, r)| {
                    self.render_table_row(p, now_ts, idx, r, selected_id == Some(r.id.as_str()), cx)
                        .into_any_element()
                })
                .collect()
        };

        let failed_in_view = filtered
            .iter()
            .filter(|r| {
                matches!(
                    self.subs.effective_state(r, self.ext_loading),
                    ResourceSyncState::Failed { .. }
                )
            })
            .count();
        let stale_in_view = filtered
            .iter()
            .filter(|r| {
                matches!(
                    self.subs.effective_state(r, self.ext_loading),
                    ResourceSyncState::Stale { .. }
                )
            })
            .count();
        let footer_summary = if failed_in_view > 0 {
            format!(
                "共 {} 项 · {} 项更新异常（可点击重试）",
                filtered.len(),
                failed_in_view
            )
        } else if stale_in_view > 0 {
            format!(
                "共 {} 项 · {} 项超过 3 天未更新",
                filtered.len(),
                stale_in_view
            )
        } else {
            format!("共 {} 项 · 已全部同步", filtered.len())
        };

        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_2p5()
            // Controls row: Tabs + Search + Sort + Inspector toggle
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
                            .child(
                                h_flex()
                                    .id("subs-sort-btn")
                                    .test_support()
                                    .h(px(30.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if self.subs.sort == ResourceSort::Default {
                                        p.border_strong
                                    } else {
                                        p.accent.opacity(0.5)
                                    })
                                    .bg(if self.subs.sort == ResourceSort::Default {
                                        p.surface
                                    } else {
                                        p.accent_soft
                                    })
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(if self.subs.sort == ResourceSort::Default {
                                        p.fg_secondary
                                    } else {
                                        p.accent
                                    })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.subs.sort = this.subs.sort.next();
                                        cx.notify();
                                    }))
                                    .child(
                                        Icon::new(IconName::SortDescending)
                                            .size(px(12.))
                                            .text_color(
                                                if self.subs.sort == ResourceSort::Default {
                                                    p.fg_muted
                                                } else {
                                                    p.accent
                                                },
                                            ),
                                    )
                                    .child(self.subs.sort.label()),
                            )
                            .when(!self.subs.inspector_open, |el| {
                                el.child(
                                    h_flex()
                                        .id("subs-open-inspector")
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
                                        .hover(move |s| {
                                            s.bg(p.surface_hover).border_color(p.accent)
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.subs.inspector_open = true;
                                            if let Some(sel) =
                                                this.current_selected_resource().cloned()
                                            {
                                                this.subs.ensure_preview_loaded(&sel);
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
                    // Table Header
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
                            .child(div().flex_1().min_w_0().child("名称与来源"))
                            .child(div().w(px(72.)).flex_shrink_0().child("规模 / 命中"))
                            .child(div().w(px(82.)).flex_shrink_0().child("关联策略"))
                            .child(div().w(px(74.)).flex_shrink_0().child("状态"))
                            .child(div().w(px(44.)).flex_shrink_0().text_right().child("更新"))
                            .child(div().w(px(50.)).flex_shrink_0().text_right().child("操作")),
                    )
                    // Rows
                    .child(
                        div()
                            .id("subs-table-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(v_flex().w_full().flex_shrink_0().children(rows)),
                    )
                    // Table Footer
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
                            .child(footer_summary)
                            .child("点击行查看节点、规则内容与文件操作"),
                    ),
            )
    }

    fn render_table_row(
        &self,
        p: Palette,
        now_ts: u64,
        idx: usize,
        r: &ExternalResource,
        is_selected: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let st = self.subs.effective_state(r, self.ext_loading);
        let is_updating = matches!(st, ResourceSyncState::Updating);
        let is_failed = matches!(st, ResourceSyncState::Failed { .. });

        let (icon_name, icon_col) = match r.source_kind {
            ResourceSourceKind::Include | ResourceSourceKind::PolicyPath => {
                (IconName::Globe, p.accent)
            }
            ResourceSourceKind::LocalList if r.is_proxy_source() => (IconName::HardDrive, p.violet),
            ResourceSourceKind::LocalList | ResourceSourceKind::RemoteRuleset => {
                (IconName::FileText, p.teal)
            }
        };

        let rid_select = r.id.clone();
        let rid_refresh = r.id.clone();
        let rid_retry = r.id.clone();
        let rid_copy = r.id.clone();

        // Compact source sub-label (no redundant "外部规则集"!)
        let source_meta = if r.is_proxy_source() {
            r.type_badge.clone()
        } else {
            let host = r.source_host_tag();
            if let Some(sz) = r.file_size_bytes {
                format!("{host} · {}", format_bytes(sz))
            } else {
                host
            }
        };

        let scale_text = match (r.is_proxy_source(), r.item_count) {
            (true, Some(n)) => format!("{n} 节点"),
            (true, None) => "节点源".to_string(),
            (false, Some(n)) => format!("{} 条", format_compact_count(n)),
            (false, None) => "—".to_string(),
        };

        let primary_policy = r.bound_policies.first().cloned();
        let extra_policy_cnt = r.bound_policies.len().saturating_sub(1);

        let status_pill: AnyElement = match &st {
            ResourceSyncState::Updating => h_flex()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(p.accent_soft)
                .items_center()
                .gap_1()
                .child(spinning_icon(
                    SharedString::from(format!("subs-row-spin-{idx}")),
                    px(11.),
                    p.accent,
                ))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.accent)
                        .child("更新中"),
                )
                .into_any_element(),
            ResourceSyncState::Failed { .. } => h_flex()
                .id(SharedString::from(format!("subs-row-retry-{idx}")))
                .test_support()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(p.danger.opacity(0.14))
                .border_1()
                .border_color(p.danger.opacity(0.35))
                .items_center()
                .gap_1()
                .cursor_pointer()
                .hover(move |s| s.bg(p.danger.opacity(0.22)).border_color(p.danger))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.refresh_single_resource(rid_retry.clone(), cx);
                }))
                .child(
                    Icon::new(IconName::CircleAlert)
                        .size(px(11.))
                        .text_color(p.danger),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.danger)
                        .child("重试"),
                )
                .into_any_element(),
            ResourceSyncState::Stale { days } => h_flex()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(p.warning.opacity(0.15))
                .items_center()
                .gap_1()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size(px(11.))
                        .text_color(p.warning),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.warning)
                        .child(format!("{days}天未更")),
                )
                .into_any_element(),
            ResourceSyncState::Active => h_flex()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(p.success.opacity(0.13))
                .items_center()
                .gap_1()
                .child(color_dot(p.success, px(5.)))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.success)
                        .child("活跃"),
                )
                .into_any_element(),
            ResourceSyncState::Ready => h_flex()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(p.success.opacity(0.12))
                .items_center()
                .gap_1()
                .child(color_dot(p.success, px(5.)))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.success)
                        .child("就绪"),
                )
                .into_any_element(),
        };

        h_flex()
            .id(SharedString::from(format!("subs-row-{idx}")))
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
                this.select_subscription_resource(rid_select.clone(), cx);
            }))
            // Left active bar when selected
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
            // Col 1: Icon + Title + concise source tag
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
                            .bg(icon_col.opacity(0.12))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(Icon::new(icon_name).size(px(13.)).text_color(icon_col)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .truncate()
                                    .child(r.title.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .truncate()
                                    .child(source_meta),
                            ),
                    ),
            )
            // Col 2: Scale / Hits
            .child(
                v_flex()
                    .w(px(72.))
                    .flex_shrink_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg)
                            .truncate()
                            .child(scale_text),
                    )
                    .when(r.hit_count > 0, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.accent)
                                .child(format!("{} 命中", r.hit_count)),
                        )
                    }),
            )
            // Col 3: Bound policy badge(s)
            .child(
                h_flex()
                    .w(px(82.))
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .overflow_hidden()
                    .when_some(primary_policy, |el, pol| {
                        let gcol = p.group_color(&pol);
                        el.child(
                            h_flex()
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .bg(gcol.opacity(0.12))
                                .border_1()
                                .border_color(gcol.opacity(0.24))
                                .items_center()
                                .gap_1()
                                .max_w(if extra_policy_cnt > 0 {
                                    px(60.)
                                } else {
                                    px(82.)
                                })
                                .child(color_dot(gcol, px(5.)))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(gcol)
                                        .truncate()
                                        .child(pol),
                                ),
                        )
                        .when(extra_policy_cnt > 0, |e| {
                            e.child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .flex_shrink_0()
                                    .child(format!("+{extra_policy_cnt}")),
                            )
                        })
                    })
                    .when(r.bound_policies.is_empty(), |el| {
                        el.child(div().text_xs().text_color(p.fg_muted).child("未绑定"))
                    }),
            )
            // Col 4: Status pill
            .child(h_flex().w(px(74.)).flex_shrink_0().child(status_pill))
            // Col 5: Relative updated time
            .child(
                div()
                    .w(px(44.))
                    .flex_shrink_0()
                    .text_right()
                    .text_xs()
                    .text_color(p.fg_muted)
                    .child(r.relative_updated_label(now_ts)),
            )
            // Col 6: Per-row quick actions (Single Refresh + Copy URL/Path)
            .child(
                h_flex()
                    .w(px(50.))
                    .flex_shrink_0()
                    .justify_end()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("subs-row-refresh-{idx}")))
                            .test_support()
                            .w(px(24.))
                            .h(px(24.))
                            .rounded_md()
                            .border_1()
                            .border_color(if is_failed {
                                p.danger.opacity(0.45)
                            } else {
                                p.border
                            })
                            .bg(p.surface)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| {
                                s.bg(p.surface_hover).border_color(if is_failed {
                                    p.danger
                                } else {
                                    p.accent
                                })
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.refresh_single_resource(rid_refresh.clone(), cx);
                            }))
                            .child(if is_updating {
                                spinning_icon(
                                    SharedString::from(format!("subs-act-spin-{idx}")),
                                    px(12.),
                                    p.accent,
                                )
                                .into_any_element()
                            } else {
                                Icon::new(IconName::RefreshCw)
                                    .size(px(12.))
                                    .text_color(if is_failed { p.danger } else { p.fg_secondary })
                                    .into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("subs-row-copy-{idx}")))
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
                                this.copy_resource_source(&rid_copy, cx);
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
