use super::*;

impl SurgePilotApp {
    pub(in crate::ui) fn render_groups_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let mono = cx.theme().mono_font_family.clone();

        // Build horizontal BarChart overview cards: Rules per Group + Today's Top Policy Traffic
        let total_enabled_rules = self
            .workspace
            .rules
            .iter()
            .filter(|r| r.enabled)
            .count()
            .max(1);
        let mut rule_bars: Vec<GroupBarDatum> = self
            .workspace
            .groups
            .iter()
            .map(|g| {
                let cnt = self
                    .workspace
                    .rules
                    .iter()
                    .filter(|r| r.enabled && r.group == g.id)
                    .count();
                GroupBarDatum {
                    label: SharedString::from(short_policy_label(&g.label, 10)),
                    full_name: SharedString::from(g.label.clone()),
                    value: cnt as f64,
                    value_text: SharedString::from(format!("{cnt} 条")),
                    pct: cnt as f64 / total_enabled_rules as f64 * 100.0,
                    color: p.group_color(&g.id),
                }
            })
            .filter(|d| d.value > 0.0)
            .collect();
        rule_bars.sort_by(|a, b| {
            b.value
                .partial_cmp(&a.value)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        rule_bars.truncate(6);

        let policy_bars: Vec<GroupBarDatum> = self
            .traffic.hourly
            .as_ref()
            .map(|ht| {
                let top = ht.top_policies_grouped(5);
                let total = top.iter().map(|x| x.bytes).sum::<u64>().max(1);
                let palette = [p.accent, p.violet, p.info, p.warning, p.teal];
                let mut cidx = 0usize;
                top.into_iter()
                    .map(|pol| {
                        let color = if pol.policy.eq_ignore_ascii_case("DIRECT") {
                            p.success
                        } else if pol.policy == "其他节点" {
                            p.fg_muted
                        } else {
                            let c = palette[cidx % palette.len()];
                            cidx += 1;
                            c
                        };
                        GroupBarDatum {
                            label: SharedString::from(short_policy_label(&pol.policy, 12)),
                            full_name: SharedString::from(pol.policy),
                            value: (pol.bytes as f64 / (1024.0 * 1024.0)).max(0.1),
                            value_text: SharedString::from(format_bytes(pol.bytes)),
                            pct: pol.bytes as f64 / total as f64 * 100.0,
                            color,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        let bar_corners = Corners {
            top_left: px(0.),
            bottom_left: px(0.),
            top_right: px(5.),
            bottom_right: px(5.),
        };

        let overview_charts: Option<AnyElement> = if !rule_bars.is_empty()
            || !policy_bars.is_empty()
        {
            Some(
                h_flex()
                    .w_full()
                    .items_stretch()
                    .gap_3()
                    .when(!rule_bars.is_empty(), |el| {
                        let chart_h = px((rule_bars.len() as f32 * 28.0 + 18.0).max(120.0));
                        el.child(
                            card(p)
                                .flex_1()
                                .min_w_0()
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_2p5()
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child("策略组规则分布"),
                                        )
                                        .child(
                                            div().text_size(px(11.)).text_color(p.fg_muted).child(
                                                format!("共 {} 条启用规则", total_enabled_rules),
                                            ),
                                        ),
                                )
                                .child(
                                    div().w_full().h(chart_h).child(
                                        BarChart::new(rule_bars)
                                            .id("grp-rules-bar")
                                            .alignment(BarAlignment::Left)
                                            .band(|d| d.label.clone())
                                            .value(|d| d.value)
                                            .fill_gradient(|d, _, _| {
                                                [
                                                    linear_color_stop(d.color.opacity(0.62), 0.0),
                                                    linear_color_stop(d.color, 1.0),
                                                ]
                                            })
                                            .corner_radii(bar_corners)
                                            .min_length(4.0)
                                            .max_band_width(px(18.))
                                            .grid(false)
                                            .value_axis(false)
                                            .label(|d| d.value_text.clone())
                                            .label_color(|d| d.color)
                                            .tooltip_title(|d| d.full_name.clone())
                                            .tooltip_value(|d, _| {
                                                SharedString::from(format!(
                                                    "{} ({:.1}%)",
                                                    d.value_text, d.pct
                                                ))
                                            })
                                            .appear_key(self.view_transition_seq),
                                    ),
                                ),
                        )
                    })
                    .when(!policy_bars.is_empty(), |el| {
                        let chart_h = px((policy_bars.len() as f32 * 28.0 + 18.0).max(120.0));
                        el.child(
                            card(p)
                                .flex_1()
                                .min_w_0()
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_2p5()
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child("今日主力出口流量 Top"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .font_family(mono.clone())
                                                .text_color(p.fg_muted)
                                                .child(
                                                    self.traffic.hourly
                                                        .as_ref()
                                                        .map(|h| {
                                                            format!(
                                                                "合计 {}",
                                                                format_bytes(h.total_today_bytes())
                                                            )
                                                        })
                                                        .unwrap_or_default(),
                                                ),
                                        ),
                                )
                                .child(
                                    div().w_full().h(chart_h).child(
                                        BarChart::new(policy_bars)
                                            .id("grp-traffic-bar")
                                            .alignment(BarAlignment::Left)
                                            .band(|d| d.label.clone())
                                            .value(|d| d.value)
                                            .fill_gradient(|d, _, _| {
                                                [
                                                    linear_color_stop(d.color.opacity(0.62), 0.0),
                                                    linear_color_stop(d.color, 1.0),
                                                ]
                                            })
                                            .corner_radii(bar_corners)
                                            .min_length(4.0)
                                            .max_band_width(px(18.))
                                            .grid(false)
                                            .value_axis(false)
                                            .label(|d| d.value_text.clone())
                                            .label_color(|d| d.color)
                                            .tooltip_title(|d| d.full_name.clone())
                                            .tooltip_value(|d, _| {
                                                SharedString::from(format!(
                                                    "{} ({:.1}%)",
                                                    d.value_text, d.pct
                                                ))
                                            })
                                            .appear_key(self.traffic.telemetry_seq),
                                    ),
                                ),
                        )
                    })
                    .into_any_element(),
            )
        } else {
            None
        };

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
                let is_expanded = self.groups.expanded_nodes.as_deref() == Some(g.id.as_str());
                let is_testing = self.groups.testing_id.as_deref() == Some(g.id.as_str());
                let latency_info = self.groups.latency_results.get(&g.id).cloned();
                let is_builtin = g.id == "DIRECT" || g.id == "REJECT";
                let gcol = p.group_color(&g.id);
                let today_bytes = self.traffic.hourly.as_ref().and_then(|ht| {
                    ht.policies
                        .iter()
                        .find(|pol| {
                            pol.policy.eq_ignore_ascii_case(&g.id)
                                || (!g.selected_node.is_empty()
                                    && pol.policy.eq_ignore_ascii_case(&g.selected_node))
                        })
                        .map(|pol| pol.bytes)
                });

                let gid_filter = g.id.clone();
                let gid_expand = g.id.clone();
                let gid_test = g.id.clone();
                let gid_source = g.id.clone();
                let is_select_group = g.kind.contains("手动选择")
                    || g.kind.to_ascii_lowercase().contains("select");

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
                                                    )
                                                    .when_some(today_bytes, |el, tb| {
                                                        el.child(
                                                            div()
                                                                .text_size(px(11.))
                                                                .font_family(mono.clone())
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .px_2()
                                                                .py_0p5()
                                                                .rounded_full()
                                                                .bg(gcol.opacity(0.11))
                                                                .text_color(gcol)
                                                                .child(format!(
                                                                    "今日 {}",
                                                                    format_bytes(tb)
                                                                )),
                                                        )
                                                    }),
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
                                    .when(!is_builtin && is_select_group, |el| {
                                        el.child(
                                            h_flex()
                                                .id(SharedString::from(format!("grp-source-{idx}")))
                                                .test_support()
                                                .w(px(92.))
                                                .py_1p5()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(p.border_strong)
                                                .bg(p.surface)
                                                .items_center()
                                                .justify_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg)
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(p.surface_hover).border_color(p.accent)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open_group_source_modal(
                                                        gid_source.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child(
                                                    Icon::new(IconName::Globe)
                                                        .size(px(12.))
                                                        .text_color(p.accent),
                                                )
                                                .child("切换订阅"),
                                        )
                                    })
                                    .when(!is_builtin && self.surge_cli_ready, |el| {
                                        el.child(
                                            h_flex()
                                                .id(SharedString::from(format!("grp-test-{idx}")))
                                                .test_support()
                                                .w(px(92.))
                                                .py_1p5()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(p.border_strong)
                                                .bg(p.surface)
                                                .items_center()
                                                .justify_center()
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
                                        h_flex()
                                            .id(SharedString::from(format!("grp-view-rules-{idx}")))
                                            .test_support()
                                            .w(px(118.))
                                            .py_1p5()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(gcol.opacity(0.28))
                                            .bg(gcol.opacity(0.09))
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(gcol)
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.bg(gcol.opacity(0.16)).border_color(gcol)
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.routes.filter_group_id = Some(gid_filter.clone());
                                                this.switch_view(ActiveView::Routes, cx);
                                            }))
                                            .child(format!("查看 {rule_count} 条规则")),
                                    )
                                    .when(!g.options.is_empty(), |el| {
                                        el.child(
                                            h_flex()
                                                .id(SharedString::from(format!("grp-nodes-{idx}")))
                                                .test_support()
                                                .w(px(92.))
                                                .py_1p5()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(p.border_strong)
                                                .bg(p.surface)
                                                .items_center()
                                                .justify_center()
                                                .gap_1()
                                                .text_xs()
                                                .text_color(p.fg_secondary)
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(p.surface_hover).text_color(p.fg)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.groups.expanded_nodes = if this
                                                        .groups.expanded_nodes
                                                        .as_deref()
                                                        == Some(gid_expand.as_str())
                                                    {
                                                        None
                                                    } else {
                                                        this.groups.expand_seq =
                                                            this.groups.expand_seq.wrapping_add(1);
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
                                self.groups.expand_seq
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
                    .p_5()
                    .pb(px(88.))
                    .gap_3()
                    .children(overview_charts)
                    .children(cards),
            )
    }

    // -------------------------------------------------------------------------
    // View 5: Dedicated Route Diagnostics (Full Ruleset + Subrule Pipeline!)
    // -------------------------------------------------------------------------
}
