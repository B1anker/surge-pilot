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

        let is_mihomo = Self::services(cx).capabilities.is_mihomo;
        let local_proxies = self.workspace.local_proxy_nodes();
        let local_proxy_names: std::collections::HashSet<String> = local_proxies
            .iter()
            .map(|n| n.name.to_ascii_lowercase())
            .collect();
        let matched_local_sources: std::collections::HashMap<
            String,
            crate::surge::proxies::LocalProxySourceMatch,
        > = local_proxies
            .iter()
            .filter_map(|n| {
                crate::surge::proxies::match_local_proxy_source(
                    n,
                    &self.groups.subscription_proxies,
                )
                .map(|m| (n.name.to_ascii_lowercase(), m))
            })
            .collect();
        let can_edit_local_proxies =
            !self.workspace.is_draft_mode && self.workspace.error.is_none();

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
                let show_all_nodes = self.groups.expanded_all_nodes.contains(&g.id);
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
                let gid_expand_all = g.id.clone();
                let gid_test = g.id.clone();
                let gid_source = g.id.clone();
                let is_select_group = g.kind.contains("手动选择")
                    || g.kind.to_ascii_lowercase().contains("select");
                let is_fallback_group = g.kind.to_ascii_lowercase().contains("fallback")
                    || g.kind.contains("故障转移");

                let visible_limit = if show_all_nodes {
                    g.options.len()
                } else {
                    36.min(g.options.len())
                };
                let hidden_nodes = g.options.len().saturating_sub(visible_limit);

                let node_pills: Vec<_> = if is_expanded {
                    g.options
                        .iter()
                        .take(visible_limit)
                        .enumerate()
                        .map(|(opt_idx, opt)| {
                            let is_sel = *opt == g.selected_node;
                            let is_switching = self
                                .groups
                                .switching_target
                                .as_ref()
                                .is_some_and(|(sg, so)| sg == &g.id && so == opt);
                            let is_local_node =
                                local_proxy_names.contains(&opt.to_ascii_lowercase());
                            let local_source_match = if is_local_node {
                                matched_local_sources.get(&opt.to_ascii_lowercase()).cloned()
                            } else {
                                None
                            };
                            let rate_badge = crate::surge::proxies::extract_rate_badge(opt);
                            let local_rate_badge = local_source_match
                                .as_ref()
                                .and_then(|m| m.rate_badge.clone());
                            let can_switch =
                                is_select_group && !is_builtin && self.surge_cli_ready && !is_sel;
                            let can_promote = is_fallback_group
                                && opt_idx > 0
                                && can_edit_local_proxies
                                && !self.busy;

                            let gid_switch = g.id.clone();
                            let opt_switch = opt.clone();
                            let opt_edit = opt.clone();
                            let gid_promote = g.id.clone();
                            let opt_promote = opt.clone();

                            h_flex()
                                .id(SharedString::from(format!("grp-{idx}-opt-{opt_idx}")))
                                .test_support()
                                .px_2p5()
                                .py_1()
                                .rounded_lg()
                                .border_1()
                                .items_center()
                                .gap_1p5()
                                .border_color(if is_sel {
                                    p.success
                                } else if is_switching {
                                    p.accent
                                } else {
                                    p.border
                                })
                                .bg(if is_sel {
                                    p.success.opacity(0.13)
                                } else if is_switching {
                                    p.accent_soft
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
                                .when(can_switch, |el| {
                                    el.cursor_pointer()
                                        .hover(move |s| {
                                            s.border_color(p.accent)
                                                .bg(p.accent_soft)
                                                .text_color(p.fg)
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.select_policy_group_node(
                                                gid_switch.clone(),
                                                opt_switch.clone(),
                                                cx,
                                            );
                                        }))
                                })
                                .when(is_switching, |el| {
                                    el.child(spinning_icon(
                                        SharedString::from(format!(
                                            "grp-{idx}-opt-spin-{opt_idx}"
                                        )),
                                        px(10.5),
                                        p.accent,
                                    ))
                                })
                                .when(is_sel && !is_switching, |el| {
                                    el.child(color_dot(p.success, px(5.)))
                                })
                                .child(opt.clone())
                                .when_some(rate_badge, |el, (lbl, high)| {
                                    if high {
                                        el.child(
                                            div()
                                                .px_1p5()
                                                .py(px(0.5))
                                                .rounded_md()
                                                .bg(p.warning.opacity(if p.is_dark {
                                                    0.22
                                                } else {
                                                    0.15
                                                }))
                                                .text_size(px(9.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.warning)
                                                .child(lbl),
                                        )
                                    } else {
                                        el
                                    }
                                })
                                .when_some(local_rate_badge, |el, (lbl, high)| {
                                    let col = if high { p.warning } else { p.success };
                                    el.child(
                                        div()
                                            .px_1p5()
                                            .py(px(0.5))
                                            .rounded_md()
                                            .bg(col.opacity(if p.is_dark { 0.22 } else { 0.14 }))
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(col)
                                            .child(lbl),
                                    )
                                })
                                .when(can_promote, |el| {
                                    el.child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "grp-{idx}-promote-{opt_idx}"
                                            )))
                                            .test_support()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded_md()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .text_size(px(10.))
                                            .text_color(p.fg_muted)
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.border_color(p.accent).text_color(p.accent)
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.promote_fallback_group_member(
                                                    gid_promote.clone(),
                                                    opt_promote.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child("设为首选"),
                                    )
                                })
                                .when(is_local_node && can_edit_local_proxies, |el| {
                                    el.child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "grp-{idx}-edit-lp-{opt_idx}"
                                            )))
                                            .test_support()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded_md()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .text_size(px(10.))
                                            .text_color(p.accent)
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.border_color(p.accent).bg(p.accent_soft)
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.open_edit_local_proxy_modal(
                                                    &opt_edit, window, cx,
                                                );
                                            }))
                                            .child("换出口"),
                                    )
                                })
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
                        let helper_hint = if is_select_group && !is_builtin && self.surge_cli_ready
                        {
                            Some("点击任意节点即可实时切换该策略组出口；橙色标签为高倍率节点")
                        } else if is_fallback_group && can_edit_local_proxies {
                            Some("Fallback 组按顺序自动容灾：可点「设为首选」调整优先级，或点「换出口」切换该节点底层出口 / 刷新 IP")
                        } else {
                            None
                        };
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
                                .when_some(helper_hint, |v, hint| {
                                    v.child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.fg_muted)
                                            .child(hint),
                                    )
                                })
                                .child(h_flex().flex_wrap().gap_1p5().children(node_pills))
                                .when(hidden_nodes > 0, |v| {
                                    let gid_more = gid_expand_all.clone();
                                    v.child(
                                        h_flex()
                                            .id(SharedString::from(format!("grp-more-nodes-{idx}")))
                                            .test_support()
                                            .pt_1()
                                            .items_center()
                                            .gap_1()
                                            .text_size(px(11.5))
                                            .text_color(p.accent)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.groups
                                                    .expanded_all_nodes
                                                    .insert(gid_more.clone());
                                                cx.notify();
                                            }))
                                            .child(Icon::new(IconName::Plus).size(px(11.)))
                                            .child(format!(
                                                "展开剩余 {hidden_nodes} 个节点（共 {} 个）",
                                                g.options.len()
                                            )),
                                    )
                                }),
                        ))
                    })
            })
            .collect();

        // Generic Local Static Proxies ([Proxy] on Surge, `proxies:` on mihomo) management section
        const LOCAL_PROXY_COLLAPSE_THRESHOLD: usize = 5;
        const LOCAL_PROXY_PAGE_SIZE: usize = 36;
        let local_proxies_card: Option<AnyElement> = if !local_proxies.is_empty()
            || can_edit_local_proxies
        {
            let should_collapse_lp = local_proxies.len() > LOCAL_PROXY_COLLAPSE_THRESHOLD;
            let lp_expanded = !should_collapse_lp || self.groups.local_proxies_expanded;
            let lp_visible_limit = if !should_collapse_lp || self.groups.local_proxies_show_all {
                local_proxies.len()
            } else {
                LOCAL_PROXY_PAGE_SIZE.min(local_proxies.len())
            };
            let lp_hidden_count = local_proxies.len().saturating_sub(lp_visible_limit);

            let rows: Vec<AnyElement> = if lp_expanded {
                local_proxies
                    .iter()
                    .take(lp_visible_limit)
                    .enumerate()
                    .map(|(lp_idx, node)| {
                        let is_testing_lp =
                            self.groups.testing_policy.as_deref() == Some(node.name.as_str());
                        let lp_latency = self.groups.policy_latency_results.get(&node.name).cloned();
                        let source_match = matched_local_sources
                            .get(&node.name.to_ascii_lowercase())
                            .cloned();
                        let name_test = node.name.clone();
                    let name_edit = node.name.clone();
                    let masked = node.masked_params();
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_2p5()
                        .rounded_xl()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .flex_wrap()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child(node.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py(px(0.5))
                                                .rounded_md()
                                                .bg(p.accent_soft)
                                                .font_family(mono.clone())
                                                .text_size(px(10.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.accent)
                                                .child(node.protocol.to_ascii_uppercase()),
                                        )
                                        .when(node.is_ip_server(), |el| {
                                            el.child(
                                                div()
                                                    .px_1p5()
                                                    .py(px(0.5))
                                                    .rounded_md()
                                                    .bg(p.success.opacity(if p.is_dark {
                                                        0.16
                                                    } else {
                                                        0.10
                                                    }))
                                                    .text_size(px(10.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.success)
                                                    .child("纯 IP"),
                                            )
                                        })
                                        .child(
                                            div()
                                                .font_family(mono.clone())
                                                .text_size(px(11.5))
                                                .text_color(p.fg_secondary)
                                                .child(node.endpoint()),
                                        )
                                        .when_some(source_match, |el, m| {
                                            let badge = m.rate_badge;
                                            let src_name = m.source_name;
                                            el.child(
                                                h_flex()
                                                    .px_1p5()
                                                    .py(px(0.5))
                                                    .rounded_md()
                                                    .bg(p.surface)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .items_center()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(p.fg_secondary)
                                                            .child(format!("出口: {src_name}")),
                                                    )
                                                    .when_some(badge, |b, (lbl, high)| {
                                                        let col =
                                                            if high { p.warning } else { p.success };
                                                        b.child(
                                                            div()
                                                                .px_1()
                                                                .rounded_sm()
                                                                .bg(col.opacity(if p.is_dark {
                                                                    0.22
                                                                } else {
                                                                    0.14
                                                                }))
                                                                .text_size(px(9.5))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(col)
                                                                .child(lbl),
                                                        )
                                                    }),
                                            )
                                        })
                                        .when_some(lp_latency, |el, lat| {
                                            let err = lat.starts_with("测速失败");
                                            let c = if err { p.danger } else { p.success };
                                            el.child(
                                                div()
                                                    .px_1p5()
                                                    .py(px(0.5))
                                                    .rounded_md()
                                                    .bg(c.opacity(0.12))
                                                    .text_size(px(10.5))
                                                    .text_color(c)
                                                    .truncate()
                                                    .child(lat),
                                            )
                                        }),
                                )
                                .when(!masked.is_empty(), |v| {
                                    v.child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_size(px(10.5))
                                            .text_color(p.fg_muted)
                                            .truncate()
                                            .child(masked),
                                    )
                                }),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .flex_shrink_0()
                                .when(self.surge_cli_ready, |el| {
                                    el.child(
                                        h_flex()
                                            .id(SharedString::from(format!("lp-row-test-{lp_idx}")))
                                            .test_support()
                                            .px_2p5()
                                            .h_7()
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
                                                s.bg(p.surface_hover).border_color(p.accent)
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.test_single_local_proxy(
                                                    name_test.clone(),
                                                    cx,
                                                );
                                            }))
                                            .when(is_testing_lp, |e| {
                                                e.child(spinning_icon(
                                                    SharedString::from(format!(
                                                        "lp-row-spin-{lp_idx}"
                                                    )),
                                                    px(11.),
                                                    p.accent,
                                                ))
                                            })
                                            .child(if is_testing_lp { "测速中" } else { "测速" }),
                                    )
                                })
                                .when(can_edit_local_proxies, |el| {
                                    el.child(
                                        h_flex()
                                            .id(SharedString::from(format!("lp-row-edit-{lp_idx}")))
                                            .test_support()
                                            .px_2p5()
                                            .h_7()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(p.accent.opacity(0.35))
                                            .bg(p.accent_soft)
                                            .items_center()
                                            .gap_1()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.accent)
                                            .cursor_pointer()
                                            .hover(move |s| s.border_color(p.accent))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_edit_local_proxy_modal(
                                                    &name_edit, window, cx,
                                                );
                                            }))
                                            .child("换出口 / 编辑"),
                                    )
                                }),
                        )
                        .into_any_element()
                })
                .collect()
            } else {
                Vec::new()
            };

            Some(
                card(p)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child("本地静态节点"),
                                            )
                                            .child(
                                                div()
                                                    .px_2()
                                                    .py(px(1.))
                                                    .rounded_full()
                                                    .bg(p.surface_subtle)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .font_family(mono.clone())
                                                    .text_size(px(10.5))
                                                    .text_color(p.fg_muted)
                                                    .child(format!("{}", local_proxies.len())),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(p.fg_muted)
                                            .child(if should_collapse_lp && !lp_expanded {
                                                if is_mihomo {
                                                    format!(
                                                        "主配置 proxies: 共 {} 个节点，已默认折叠（点击右侧展开查看或管理）",
                                                        local_proxies.len()
                                                    )
                                                } else {
                                                    format!(
                                                        "主配置 [Proxy] 共 {} 个节点，已默认折叠（点击右侧展开查看或管理）",
                                                        local_proxies.len()
                                                    )
                                                }
                                            } else if is_mihomo {
                                                "管理主配置 proxies: 中的手写静态节点（自建服务器、固定 IP 或 DNS 保底中继），支持从订阅节点一键更换出口并固化纯 IP".to_string()
                                            } else {
                                                "管理主配置 [Proxy] 中的手写静态节点（自建服务器、固定 IP 或 DNS 保底中继），支持从订阅节点一键更换出口并固化纯 IP".to_string()
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .when(should_collapse_lp, |el| {
                                        el.child(
                                            h_flex()
                                                .id("lp-toggle-expand-btn")
                                                .test_support()
                                                .px_3()
                                                .h_8()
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
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.groups.local_proxies_expanded =
                                                        !this.groups.local_proxies_expanded;
                                                    if !this.groups.local_proxies_expanded {
                                                        this.groups.local_proxies_show_all = false;
                                                    }
                                                    cx.notify();
                                                }))
                                                .child(if lp_expanded {
                                                    "收起".to_string()
                                                } else {
                                                    format!("展开 {} 节点", local_proxies.len())
                                                })
                                                .child(spring_chevron(
                                                    "chev-local-proxies",
                                                    lp_expanded,
                                                    px(12.),
                                                    p.fg_muted,
                                                )),
                                        )
                                    })
                                    .when(can_edit_local_proxies, |el| {
                                        el.child(
                                            h_flex()
                                                .id("lp-add-new-btn")
                                                .test_support()
                                                .px_3()
                                                .h_8()
                                                .rounded_lg()
                                                .bg(p.primary_bg())
                                                .text_color(p.accent_fg)
                                                .shadow(p.accent_shadows())
                                                .items_center()
                                                .gap_1()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .hover(move |s| s.bg(p.primary_bg_hover()))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.open_create_local_proxy_modal(window, cx);
                                                }))
                                                .child(Icon::new(IconName::Plus).size(px(12.)))
                                                .child("新增节点"),
                                        )
                                    }),
                            ),
                    )
                    .when(local_proxies.is_empty(), |el| {
                        el.child(
                            div()
                                .w_full()
                                .py_4()
                                .text_center()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .child(if is_mihomo {
                                    "主配置 proxies: 中暂无手写静态节点，点击右上角「新增节点」添加"
                                } else {
                                    "主配置 [Proxy] 中暂无手写静态节点，点击右上角「新增节点」添加"
                                }),
                        )
                    })
                    .when(lp_expanded && !rows.is_empty(), |el| {
                        el.child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .children(rows)
                                .when(lp_hidden_count > 0, |v| {
                                    v.child(
                                        h_flex()
                                            .id("lp-more-nodes-btn")
                                            .test_support()
                                            .pt_1()
                                            .items_center()
                                            .gap_1()
                                            .text_size(px(11.5))
                                            .text_color(p.accent)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.groups.local_proxies_show_all = true;
                                                cx.notify();
                                            }))
                                            .child(Icon::new(IconName::Plus).size(px(11.)))
                                            .child(format!(
                                                "展开剩余 {lp_hidden_count} 个节点（共 {} 个）",
                                                local_proxies.len()
                                            )),
                                    )
                                }),
                        )
                    })
                    .into_any_element(),
            )
        } else {
            None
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
                    .p_5()
                    .pb(px(88.))
                    .gap_3()
                    .children(overview_charts)
                    .children(local_proxies_card)
                    .children(cards),
            )
    }

    // -------------------------------------------------------------------------
    // View 5: Dedicated Route Diagnostics (Full Ruleset + Subrule Pipeline!)
    // -------------------------------------------------------------------------
}
