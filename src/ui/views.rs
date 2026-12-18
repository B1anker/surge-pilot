use super::style::{
    Palette, animated_panel, breathing_dot, card, color_dot, spinning_icon, spring_chevron,
};
use super::*;

impl SurgePilotApp {
    // -------------------------------------------------------------------------
    // View 2: Live Traffic (Grouped by App)
    // -------------------------------------------------------------------------
    pub(super) fn render_live_traffic_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);

        let quick_groups: Vec<PolicyGroup> = self
            .workspace
            .groups
            .iter()
            .filter(|g| g.id != "REJECT" && g.id != "DNS Relay")
            .take(6)
            .cloned()
            .collect();

        let cards: Vec<AnyElement> = if self.live_traffic.is_empty() {
            vec![
                card(p)
                    .p_10()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .w(px(46.))
                            .h(px(46.))
                            .rounded_full()
                            .bg(p.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::Globe)
                                    .size(px(20.))
                                    .text_color(p.accent),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("暂无最近连接记录"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child("点击右上角「刷新实时请求」从 Surge 拉取正在联网的 App 与域名"),
                    )
                    .into_any_element(),
            ]
        } else {
            self.live_traffic
                .iter()
                .enumerate()
                .map(|(a_idx, app)| {
                    let app_override = self
                        .workspace
                        .find_active_override(&app.process, RuleType::ProcessName)
                        .cloned();

                    let app_group_pills: Vec<_> = quick_groups
                        .iter()
                        .map(|g| {
                            let is_active = app_override.as_ref().is_some_and(|r| r.group == g.id);
                            let proc_name = app.process.clone();
                            let gid = g.id.clone();
                            let gcol = p.group_color(&g.id);
                            h_flex()
                                .id(SharedString::from(format!("lt-app-{a_idx}-{}", g.id)))
                                .px_2()
                                .py_1()
                                .rounded_lg()
                                .border_1()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .cursor_pointer()
                                .when(is_active, |el| {
                                    el.bg(gcol)
                                        .border_color(gcol)
                                        .text_color(p.accent_fg)
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .when(!is_active, |el| {
                                    el.bg(p.surface)
                                        .border_color(p.border_strong)
                                        .text_color(p.fg_secondary)
                                        .hover(move |s| {
                                            s.bg(gcol.opacity(0.12))
                                                .text_color(gcol)
                                                .border_color(gcol)
                                        })
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.assign_direct(
                                        proc_name.clone(),
                                        RuleType::ProcessName,
                                        gid.clone(),
                                        "实时流量一键归组".to_string(),
                                        cx,
                                    );
                                }))
                                .when(!is_active, |el| el.child(color_dot(gcol, px(5.))))
                                .child(g.label.clone())
                        })
                        .collect();

                    let max_hits = app.hosts.iter().map(|(_, h)| *h).max().unwrap_or(1).max(1);

                    let host_rows: Vec<_> = app
                        .hosts
                        .iter()
                        .enumerate()
                        .map(|(h_idx, (host, hits))| {
                            let host_override = self
                                .workspace
                                .find_active_override(host, RuleType::DomainSuffix)
                                .cloned();

                            let host_pills: Vec<_> = quick_groups
                                .iter()
                                .map(|g| {
                                    let active =
                                        host_override.as_ref().is_some_and(|r| r.group == g.id);
                                    let h_val = host.clone();
                                    let gid = g.id.clone();
                                    let app_n = app.process.clone();
                                    let gcol = p.group_color(&g.id);
                                    div()
                                        .id(SharedString::from(format!(
                                            "lt-h-{a_idx}-{h_idx}-{}",
                                            g.id
                                        )))
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .border_1()
                                        .text_xs()
                                        .cursor_pointer()
                                        .when(active, |el| {
                                            el.bg(gcol)
                                                .border_color(gcol)
                                                .text_color(p.accent_fg)
                                                .font_weight(FontWeight::SEMIBOLD)
                                        })
                                        .when(!active, |el| {
                                            el.bg(p.surface)
                                                .border_color(p.border)
                                                .text_color(p.fg_muted)
                                                .hover(move |s| {
                                                    s.bg(gcol.opacity(0.12))
                                                        .text_color(gcol)
                                                        .border_color(gcol)
                                                })
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.assign_direct(
                                                h_val.clone(),
                                                RuleType::DomainSuffix,
                                                gid.clone(),
                                                format!("来自 {app_n}"),
                                                cx,
                                            );
                                        }))
                                        .child(g.label.clone())
                                })
                                .collect();

                            let bar_w = ((*hits as f32 / max_hits as f32) * 44.0).clamp(6.0, 44.0);

                            h_flex()
                                .w_full()
                                .flex_shrink_0()
                                .px_4()
                                .py_2p5()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .border_t_1()
                                .border_color(p.border)
                                .hover(move |s| s.bg(p.surface_hover))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2p5()
                                        .min_w_0()
                                        .flex_1()
                                        .child(
                                            div()
                                                .w(px(44.))
                                                .h(px(4.))
                                                .rounded_full()
                                                .bg(p.surface_subtle)
                                                .flex_shrink_0()
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .w(px(bar_w))
                                                        .h_full()
                                                        .rounded_full()
                                                        .bg(p.accent.opacity(0.75)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg)
                                                .truncate()
                                                .child(host.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.fg_muted)
                                                .flex_shrink_0()
                                                .child(format!("{hits} 次")),
                                        )
                                        .when_some(host_override, |el, r| {
                                            let gcol = p.group_color(&r.group);
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(gcol.opacity(0.14))
                                                    .text_color(gcol)
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .flex_shrink_0()
                                                    .child(format!("→ {}", r.group)),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .children(host_pills),
                                )
                        })
                        .collect();

                    card(p)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            h_flex()
                                .w_full()
                                .px_4()
                                .py_3()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .bg(p.surface_subtle)
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2p5()
                                        .min_w_0()
                                        .child(breathing_dot(
                                            SharedString::from(format!("lt-dot-{a_idx}")),
                                            px(6.),
                                            p.success,
                                        ))
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .truncate()
                                                .child(app.process.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(p.surface)
                                                .border_1()
                                                .border_color(p.border)
                                                .text_color(p.fg_muted)
                                                .flex_shrink_0()
                                                .child(format!("{} 次请求", app.total_hits)),
                                        )
                                        .when_some(app_override, |el, r| {
                                            let gcol = p.group_color(&r.group);
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(gcol.opacity(0.14))
                                                    .text_color(gcol)
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .flex_shrink_0()
                                                    .child(format!("整 App → {}", r.group)),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .flex_shrink_0()
                                        .child(
                                            div().text_xs().text_color(p.fg_muted).child("整 App:"),
                                        )
                                        .children(app_group_pills),
                                ),
                        )
                        .children(host_rows)
                        .into_any_element()
                })
                .collect()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_6()
                    .gap_4()
                    .children(cards),
            )
    }

    // -------------------------------------------------------------------------
    // View 3: Airports & Subscriptions Management
    // -------------------------------------------------------------------------
    pub(super) fn render_subscriptions_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let mono = cx.theme().mono_font_family.clone();

        let airports: Vec<&ExternalResource> = self
            .external_resources
            .iter()
            .filter(|r| r.kind.contains("机场"))
            .collect();
        let rulesets: Vec<&ExternalResource> = self
            .external_resources
            .iter()
            .filter(|r| !r.kind.contains("机场"))
            .collect();

        let render_res_card = |r: &ExternalResource, is_airport: bool| {
            let icon = if is_airport {
                IconName::Globe
            } else {
                IconName::FileText
            };
            let accent = if is_airport { p.accent } else { p.teal };
            card(p)
                .p_4()
                .flex()
                .flex_col()
                .gap_2p5()
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_3()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2p5()
                                .min_w_0()
                                .child(
                                    div()
                                        .w(px(30.))
                                        .h(px(30.))
                                        .rounded_lg()
                                        .bg(accent.opacity(0.12))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .child(Icon::new(icon).size(px(15.)).text_color(accent)),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.fg)
                                        .truncate()
                                        .child(r.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(accent.opacity(0.12))
                                        .text_color(accent)
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex_shrink_0()
                                        .child(r.kind.clone()),
                                )
                                .child(
                                    h_flex()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(p.success.opacity(0.13))
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .child(color_dot(p.success, px(5.)))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.success)
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(r.status.clone()),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .flex_shrink_0()
                                .child(if r.updated_at.is_empty() {
                                    r.location.clone()
                                } else {
                                    format!("更新于 {}", r.updated_at)
                                }),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .px_3()
                        .py_1p5()
                        .rounded_lg()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.fg_muted)
                        .truncate()
                        .child(r.url_masked.clone()),
                )
        };

        let airport_cards: Vec<_> = airports
            .into_iter()
            .map(|r| render_res_card(r, true))
            .collect();
        let ruleset_cards: Vec<_> = rulesets
            .into_iter()
            .map(|r| render_res_card(r, false))
            .collect();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_6()
                    .gap_5()
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .gap_2p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .child("机场订阅与节点源"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_color(p.fg_muted)
                                            .child(format!("{}", airport_cards.len())),
                                    ),
                            )
                            .children(airport_cards),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .gap_2p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .child("外部规则集 RULE-SET"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_color(p.fg_muted)
                                            .child(format!("{}", ruleset_cards.len())),
                                    ),
                            )
                            .children(ruleset_cards),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // View 4: Policy Groups & Latency Test
    // -------------------------------------------------------------------------
    pub(super) fn render_groups_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);

        let cards: Vec<_> = self
            .workspace
            .groups
            .iter()
            .enumerate()
            .map(|(idx, g)| {
                let rule_count = self
                    .workspace
                    .rules
                    .iter()
                    .filter(|r| r.enabled && r.group == g.id)
                    .count();
                let is_expanded = self.expanded_group_nodes.as_deref() == Some(g.id.as_str());
                let is_testing = self.testing_group_id.as_deref() == Some(g.id.as_str());
                let latency_info = self.group_latency_results.get(&g.id).cloned();
                let is_builtin = g.id == "DIRECT" || g.id == "REJECT";
                let gcol = p.group_color(&g.id);

                let gid_filter = g.id.clone();
                let gid_expand = g.id.clone();
                let gid_test = g.id.clone();

                let node_pills: Vec<_> = if is_expanded {
                    g.options
                        .iter()
                        .take(36)
                        .map(|opt| {
                            let is_sel = *opt == g.selected_node;
                            h_flex()
                                .px_2p5()
                                .py_1()
                                .rounded_lg()
                                .border_1()
                                .items_center()
                                .gap_1()
                                .border_color(if is_sel { p.success } else { p.border })
                                .bg(if is_sel {
                                    p.success.opacity(0.13)
                                } else {
                                    p.surface_subtle
                                })
                                .text_xs()
                                .font_weight(if is_sel {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if is_sel { p.success } else { p.fg_secondary })
                                .when(is_sel, |el| el.child(color_dot(p.success, px(5.))))
                                .child(opt.clone())
                        })
                        .collect()
                } else {
                    Vec::new()
                };

                card(p)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_3()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_3()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .w(px(34.))
                                            .h(px(34.))
                                            .rounded_xl()
                                            .bg(gcol.opacity(0.13))
                                            .border_1()
                                            .border_color(gcol.opacity(0.24))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_shrink_0()
                                            .child(color_dot(gcol, px(10.))),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .min_w_0()
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(p.fg)
                                                            .child(g.label.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .px_2()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .bg(p.surface_subtle)
                                                            .border_1()
                                                            .border_color(p.border)
                                                            .text_color(p.fg_muted)
                                                            .child(g.kind.clone()),
                                                    ),
                                            )
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(color_dot(p.success, px(6.)))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(p.fg_secondary)
                                                            .truncate()
                                                            .child(g.subtitle()),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .when(!is_builtin && self.surge_cli_ready, |el| {
                                        el.child(
                                            h_flex()
                                                .id(SharedString::from(format!("grp-test-{idx}")))
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(p.border_strong)
                                                .bg(p.surface)
                                                .items_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg)
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(p.surface_hover).border_color(p.accent)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.run_group_latency_test(
                                                        gid_test.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .when(is_testing, |el| {
                                                    el.child(spinning_icon(
                                                        SharedString::from(format!(
                                                            "grp-spin-{idx}"
                                                        )),
                                                        px(12.),
                                                        p.accent,
                                                    ))
                                                })
                                                .when(!is_testing, |el| {
                                                    el.child(
                                                        Icon::new(IconName::RefreshCw)
                                                            .size(px(12.))
                                                            .text_color(p.accent),
                                                    )
                                                })
                                                .child(if is_testing {
                                                    "测速中…"
                                                } else {
                                                    "延迟测速"
                                                }),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("grp-view-rules-{idx}")))
                                            .px_2p5()
                                            .py_1p5()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(gcol.opacity(0.28))
                                            .bg(gcol.opacity(0.09))
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(gcol)
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.bg(gcol.opacity(0.16)).border_color(gcol)
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.filter_group_id = Some(gid_filter.clone());
                                                this.switch_view(ActiveView::Routes, cx);
                                            }))
                                            .child(format!("查看 {rule_count} 条规则")),
                                    )
                                    .when(!g.options.is_empty(), |el| {
                                        el.child(
                                            h_flex()
                                                .id(SharedString::from(format!("grp-nodes-{idx}")))
                                                .px_2p5()
                                                .py_1p5()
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
                                                    s.bg(p.surface_hover).text_color(p.fg)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.expanded_group_nodes = if this
                                                        .expanded_group_nodes
                                                        .as_deref()
                                                        == Some(gid_expand.as_str())
                                                    {
                                                        None
                                                    } else {
                                                        this.group_expand_seq =
                                                            this.group_expand_seq.wrapping_add(1);
                                                        Some(gid_expand.clone())
                                                    };
                                                    cx.notify();
                                                }))
                                                .child(format!("{} 节点", g.options.len()))
                                                .child(spring_chevron(
                                                    SharedString::from(format!("chev-node-{idx}")),
                                                    is_expanded,
                                                    px(12.),
                                                    p.fg_muted,
                                                )),
                                        )
                                    }),
                            ),
                    )
                    .when_some(latency_info, |el, info| {
                        let is_err = info.starts_with("测速失败");
                        let col = if is_err { p.danger } else { p.success };
                        el.child(animated_panel(
                            SharedString::from(format!("grp-lat-{idx}")),
                            h_flex()
                                .w_full()
                                .px_3()
                                .py_2()
                                .rounded_lg()
                                .bg(col.opacity(0.11))
                                .border_1()
                                .border_color(col.opacity(0.22))
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Icon::new(if is_err {
                                        IconName::CircleAlert
                                    } else {
                                        IconName::CircleCheck
                                    })
                                    .size(px(13.))
                                    .text_color(col),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(col)
                                        .child(info),
                                ),
                        ))
                    })
                    .when(is_expanded, |el| {
                        el.child(animated_panel(
                            SharedString::from(format!(
                                "grp-drawer-{idx}-{}",
                                self.group_expand_seq
                            )),
                            v_flex()
                                .pt_3()
                                .gap_2()
                                .border_t_1()
                                .border_color(p.border)
                                .child(h_flex().flex_wrap().gap_1p5().children(node_pills)),
                        ))
                    })
            })
            .collect();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_6()
                    .gap_3p5()
                    .children(cards),
            )
    }

    // -------------------------------------------------------------------------
    // View 5: Dedicated Route Diagnostics (Full Ruleset + Subrule Pipeline!)
    // -------------------------------------------------------------------------
    pub(super) fn render_diagnostics_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let is_diag_busy = self.diag_loading_query.is_some();

        let quick_domains = [
            "baidu.com",
            "github.com",
            "claude.ai",
            "chatgpt.com",
            "youtube.com",
            "huggingface.co",
        ];

        let quick_chips: Vec<_> = quick_domains
            .into_iter()
            .map(|d| {
                div()
                    .id(SharedString::from(format!("diag-q-{d}")))
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface_subtle)
                    .text_xs()
                    .text_color(p.fg_secondary)
                    .cursor_pointer()
                    .hover(move |s| {
                        s.bg(p.accent_soft)
                            .text_color(p.accent)
                            .border_color(p.accent.opacity(0.5))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.diag_input.update(cx, |inp, cx| {
                            inp.set_value(d.to_string(), window, cx);
                        });
                        this.run_diagnostics_for(d, cx);
                    }))
                    .child(d)
            })
            .collect();

        let history_cards: Vec<AnyElement> = if self.diag_history.is_empty() {
            vec![
                card(p)
                    .p_10()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .w(px(46.))
                            .h(px(46.))
                            .rounded_full()
                            .bg(p.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::Inspector)
                                    .size(px(20.))
                                    .text_color(p.accent),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("输入任意域名或点击上方示例开始路由诊断"),
                    )
                    .child(div().text_xs().text_color(p.fg_muted).child(
                        "异步调用 Surge 引擎，完整展示：命中规则/规则集名（如 ChinaMax.list）、子规则、策略组与最终落地节点",
                    ))
                    .into_any_element(),
            ]
        } else {
            self.diag_history
                .iter()
                .enumerate()
                .map(|(idx, exp)| {
                    let pg_col = p.group_color(&exp.policy_group);
                    let rule_col = if exp.is_ruleset_match() {
                        p.success
                    } else if exp.is_final_fallback() {
                        p.warning
                    } else {
                        p.accent
                    };
                    animated_panel(
                        SharedString::from(format!("diag-card-{idx}-{}", exp.query)),
                        card(p)
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(p.fg)
                                                    .child(exp.query.clone()),
                                            )
                                            .when(exp.is_ruleset_match(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_full()
                                                        .bg(p.success.opacity(0.13))
                                                        .text_color(p.success)
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .child("外部规则集命中"),
                                                )
                                            })
                                            .when(exp.is_final_fallback(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_full()
                                                        .bg(p.warning.opacity(0.14))
                                                        .text_color(p.warning)
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .child("默认兜底 FINAL"),
                                                )
                                            }),
                                    )
                                    .child(div().text_xs().text_color(p.fg_muted).child(format!(
                                        "{} · 耗时 {}",
                                        exp.rule_source, exp.duration
                                    ))),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .p_3()
                                    .rounded_xl()
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .items_center()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_lg()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg)
                                            .child(exp.query.clone()),
                                    )
                                    .child(
                                        Icon::new(IconName::ArrowRight)
                                            .size(px(12.))
                                            .text_color(p.fg_muted),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_lg()
                                            .bg(rule_col.opacity(0.12))
                                            .border_1()
                                            .border_color(rule_col.opacity(0.28))
                                            .text_color(rule_col)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(exp.display_rule()),
                                    )
                                    .when(!exp.matched_subrule.is_empty(), |el| {
                                        el.child(
                                            Icon::new(IconName::ArrowRight)
                                                .size(px(12.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .px_2p5()
                                                .py_1()
                                                .rounded_lg()
                                                .bg(p.teal.opacity(0.12))
                                                .border_1()
                                                .border_color(p.teal.opacity(0.25))
                                                .text_color(p.teal)
                                                .child(exp.matched_subrule.clone()),
                                        )
                                    })
                                    .when(!exp.policy_group.is_empty(), |el| {
                                        el.child(
                                            Icon::new(IconName::ArrowRight)
                                                .size(px(12.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(
                                            h_flex()
                                                .px_2p5()
                                                .py_1()
                                                .rounded_lg()
                                                .bg(pg_col.opacity(0.14))
                                                .items_center()
                                                .gap_1p5()
                                                .child(color_dot(pg_col, px(6.)))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(pg_col)
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .child(exp.policy_group.clone()),
                                                ),
                                        )
                                    })
                                    .when(!exp.final_node.is_empty(), |el| {
                                        el.child(
                                            Icon::new(IconName::ArrowRight)
                                                .size(px(12.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .px_2p5()
                                                .py_1()
                                                .rounded_lg()
                                                .bg(p.surface)
                                                .border_1()
                                                .border_color(p.border_strong)
                                                .text_color(p.fg)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(exp.final_node.clone()),
                                        )
                                    }),
                            ),
                    )
                    .into_any_element()
                })
                .collect()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_6()
                    .gap_4()
                    .child(
                        card(p)
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_2p5()
                                    .items_center()
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .h(px(38.))
                                            .items_center()
                                            .gap_1()
                                            .pl_3()
                                            .pr_2()
                                            .rounded_xl()
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .bg(p.surface_subtle)
                                            .child(
                                                Icon::new(IconName::Inspector)
                                                    .size(px(15.))
                                                    .text_color(p.accent),
                                            )
                                            .child(div().flex_1().child(
                                                Input::new(&self.diag_input).appearance(false),
                                            )),
                                    )
                                    .child(
                                        h_flex()
                                            .id("btn-run-diag")
                                            .h(px(38.))
                                            .px_4()
                                            .rounded_xl()
                                            .bg(p.primary_gradient())
                                            .text_color(p.accent_fg)
                                            .items_center()
                                            .gap_1p5()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .shadow(p.accent_shadows())
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(p.primary_gradient_hover()))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.run_diagnostics_from_input(cx);
                                            }))
                                            .when(is_diag_busy, |el| {
                                                el.child(spinning_icon(
                                                    "diag-btn-spin",
                                                    px(13.),
                                                    p.accent_fg,
                                                ))
                                            })
                                            .when(!is_diag_busy, |el| {
                                                el.child(
                                                    Icon::new(IconName::Search)
                                                        .size(px(13.))
                                                        .text_color(p.accent_fg),
                                                )
                                            })
                                            .child(if is_diag_busy {
                                                "诊断中…"
                                            } else {
                                                "立即诊断"
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg_muted)
                                            .child("快速诊断"),
                                    )
                                    .children(quick_chips),
                            ),
                    )
                    .children(history_cards),
            )
    }

    // -------------------------------------------------------------------------
    // View 6: Change Diff Preview & Backup Center
    // -------------------------------------------------------------------------
    pub(super) fn render_changes_and_backups_view(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let mono = cx.theme().mono_font_family.clone();

        let changes = self.workspace.compute_changes();

        let change_rows: Vec<AnyElement> = if changes.is_empty() {
            vec![
                div()
                    .p_8()
                    .text_center()
                    .text_xs()
                    .text_color(p.fg_muted)
                    .child("本次会话暂无规则变更，配置与启动时保持一致。")
                    .into_any_element(),
            ]
        } else {
            changes
                .iter()
                .map(|c| {
                    let (tag, color, desc) = match c {
                        ChangeItem::Added { value, group } => {
                            ("新增 +", p.success, format!("{value} → {group}"))
                        }
                        ChangeItem::Modified { value, from, to } => {
                            ("改组 ~", p.warning, format!("{value}: {from} → {to}"))
                        }
                        ChangeItem::Removed { value, group } => {
                            ("移除 -", p.danger, format!("{value} (原属 {group})"))
                        }
                        ChangeItem::Toggled { value, enabled } => (
                            if *enabled { "启用" } else { "暂停" },
                            p.accent,
                            value.clone(),
                        ),
                        ChangeItem::Updated { value, detail } => {
                            ("改参 *", p.violet, format!("{value}: {detail}"))
                        }
                    };
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .px_4()
                        .py_2p5()
                        .items_center()
                        .gap_3()
                        .border_t_1()
                        .border_color(p.border)
                        .hover(move |s| s.bg(p.surface_hover))
                        .child(
                            div()
                                .text_xs()
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .bg(color.opacity(0.14))
                                .text_color(color)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tag),
                        )
                        .child(div().text_xs().text_color(p.fg).child(desc))
                        .into_any_element()
                })
                .collect()
        };

        let backup_rows: Vec<_> = self
            .backups
            .iter()
            .map(|b| {
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_4()
                    .py_3()
                    .justify_between()
                    .items_center()
                    .border_t_1()
                    .border_color(p.border)
                    .hover(move |s| s.bg(p.surface_hover))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .min_w_0()
                            .child(
                                div()
                                    .w(px(28.))
                                    .h(px(28.))
                                    .rounded_lg()
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(
                                        Icon::new(IconName::GalleryVerticalEnd)
                                            .size(px(13.))
                                            .text_color(p.accent),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(b.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .truncate()
                                            .child(b.path.display().to_string()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .px_2p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(p.surface_subtle)
                            .border_1()
                            .border_color(p.border)
                            .text_color(p.fg_muted)
                            .flex_shrink_0()
                            .child(format!("{} 个文件", b.file_count)),
                    )
            })
            .collect();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_6()
                    .gap_5()
                    .child(
                        card(p)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                h_flex()
                                    .px_4()
                                    .py_3()
                                    .justify_between()
                                    .items_center()
                                    .bg(p.surface_subtle)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child("与启动时对比"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(p.surface)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .text_color(p.fg_muted)
                                                    .child(format!("{} 处变更", changes.len())),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id("toggle-src-code")
                                                    .px_2p5()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(p.border_strong)
                                                    .bg(p.surface)
                                                    .text_xs()
                                                    .text_color(p.fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.bg(p.surface_hover).border_color(p.accent)
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.show_source_code =
                                                            !this.show_source_code;
                                                        cx.notify();
                                                    }))
                                                    .child(if self.show_source_code {
                                                        "收起规则预览"
                                                    } else {
                                                        "展开规则预览"
                                                    }),
                                            )
                                            .child(
                                                h_flex()
                                                    .id("copy-rules-btn")
                                                    .px_2p5()
                                                    .py_1()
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
                                                        this.copy_rules(cx);
                                                    }))
                                                    .child(
                                                        Icon::new(IconName::Copy)
                                                            .size(px(12.))
                                                            .text_color(p.fg_muted),
                                                    )
                                                    .child("复制完整 [Rule]（含私有链接）"),
                                            ),
                                    ),
                            )
                            .children(change_rows)
                            .when(self.show_source_code, |el| {
                                el.child(animated_panel(
                                    "changes-src-preview",
                                    div()
                                        .w_full()
                                        .p_4()
                                        .border_t_1()
                                        .border_color(p.border)
                                        .bg(p.canvas)
                                        .font_family(mono.clone())
                                        .text_xs()
                                        .line_height(relative(1.6))
                                        .text_color(p.fg_secondary)
                                        .child(self.workspace.render_rules(true)),
                                ))
                            }),
                    )
                    .child(
                        card(p)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                h_flex()
                                    .px_4()
                                    .py_3()
                                    .justify_between()
                                    .items_center()
                                    .bg(p.surface_subtle)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child("配置快照备份"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(p.surface)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .text_color(p.fg_muted)
                                                    .child(format!("{} 份", self.backups.len())),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .child("每次应用前自动备份完整 Profiles，随时可还原"),
                                    ),
                            )
                            .children(backup_rows),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // View 7: Final Config (expanded includes + merged local module rules)
    // -------------------------------------------------------------------------
    pub(super) fn render_final_config_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let mono = cx.theme().mono_font_family.clone();

        let config = self.workspace.render_final_config(!self.show_private_links);
        let line_count = config.lines().count();
        let section_count = config
            .lines()
            .filter(|l| l.starts_with('[') && l.ends_with(']'))
            .count();

        let header = h_flex()
            .px_4()
            .py_3()
            .justify_between()
            .items_center()
            .gap_3()
            .bg(p.surface_subtle)
            .child(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("完整生效配置"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .text_color(p.fg_muted)
                            .child(format!("{line_count} 行")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .text_color(p.fg_muted)
                            .child(format!("{section_count} 个段")),
                    )
                    .when(self.workspace.is_draft_mode, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(p.warning.opacity(0.14))
                                .text_color(p.warning)
                                .child("草稿状态 · 含未应用修改"),
                        )
                    })
                    .when(self.show_private_links, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(p.warning.opacity(0.14))
                                .text_color(p.warning)
                                .child("含私有链接与节点凭据，请勿分享"),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .id("toggle-private-links")
                            .px_2p5()
                            .py_1p5()
                            .rounded_lg()
                            .border_1()
                            .border_color(p.border_strong)
                            .bg(p.surface)
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .text_color(p.fg)
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_private_links = !this.show_private_links;
                                cx.notify();
                            }))
                            .child(
                                Icon::new(if self.show_private_links {
                                    IconName::EyeOff
                                } else {
                                    IconName::Eye
                                })
                                .size(px(12.))
                                .text_color(p.fg_muted),
                            )
                            .child(if self.show_private_links {
                                "隐藏私有链接"
                            } else {
                                "显示私有链接"
                            }),
                    )
                    .child(
                        h_flex()
                            .id("copy-final-config")
                            .px_3()
                            .py_1p5()
                            .rounded_lg()
                            .bg(p.primary_gradient())
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.accent_fg)
                            .shadow(p.accent_shadows())
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.primary_gradient_hover()))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_final_config(cx)))
                            .child(
                                Icon::new(IconName::Copy)
                                    .size(px(12.))
                                    .text_color(p.accent_fg),
                            )
                            .child("复制完整配置"),
                    ),
            );

        let body: AnyElement = if config.is_empty() {
            card(p)
                .p_8()
                .text_center()
                .text_sm()
                .text_color(p.fg_muted)
                .child(
                    self.workspace
                        .error
                        .clone()
                        .unwrap_or_else(|| "当前没有可展示的最终配置".to_string()),
                )
                .into_any_element()
        } else {
            let rows: Vec<AnyElement> = config
                .lines()
                .enumerate()
                .map(|(idx, line)| {
                    let is_section = line.starts_with('[') && line.ends_with(']');
                    let is_comment = line.trim_start().starts_with('#');
                    let color = if is_section {
                        p.accent
                    } else if is_comment {
                        p.fg_muted
                    } else {
                        p.fg
                    };
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .w(px(34.))
                                .flex_shrink_0()
                                .text_right()
                                .text_color(p.fg_muted.opacity(0.5))
                                .child(format!("{}", idx + 1)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .text_color(color)
                                .when(is_section, |el| el.font_weight(FontWeight::BOLD))
                                .child(line.to_string()),
                        )
                        .into_any_element()
                })
                .collect();

            card(p)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(header)
                .child(
                    v_flex()
                        .w_full()
                        .p_4()
                        .gap_0p5()
                        .bg(p.canvas)
                        .border_t_1()
                        .border_color(p.border)
                        .font_family(mono)
                        .text_xs()
                        .line_height(relative(1.7))
                        .children(rows),
                )
                .into_any_element()
        };

        div()
            .id("final-config-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(v_flex().w_full().flex_shrink_0().p_6().child(body))
    }
}
