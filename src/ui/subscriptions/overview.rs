use super::*;

impl SurgePilotApp {
    pub(super) fn render_deferred_subscriptions_card(
        &self,
        p: Palette,
        deferred: &[DeferredSubscription],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if deferred.is_empty() {
            return None;
        }

        let rows: Vec<AnyElement> = deferred
            .iter()
            .map(|item| {
                let url_label = if self.subs.privacy_mode {
                    format_masked_source_url(&item.original_url, true)
                } else {
                    item.original_url.clone()
                };
                let key = format!("{}-{}", item.line_index, item.original_url);
                let is_editing = self
                    .subs
                    .deferred_replacement
                    .as_ref()
                    .is_some_and(|(idx, url, _)| *idx == item.line_index && url == &item.original_url);
                let busy = self.subs.deferred_busy || self.busy;

                let buttons: AnyElement = if busy {
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .child(spinning_icon(
                            format!("deferred-spin-{key}"),
                            px(12.),
                            p.accent,
                        ))
                        .child("处理中…")
                        .into_any_element()
                } else {
                    h_flex()
                        .items_center()
                        .gap_2p5()
                        .flex_shrink_0()
                        .text_xs()
                        .child(
                            div()
                                .id(SharedString::from(format!("deferred-restore-{key}")))
                                .test_support()
                                .cursor_pointer()
                                .text_color(p.accent)
                                .hover(|s| s.underline())
                                .child("恢复原链接")
                                .on_click(cx.listener({
                                    let item = item.clone();
                                    move |app, _, _, cx| app.apply_deferred_change(item.clone(), None, cx)
                                })),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("deferred-replace-{key}")))
                                .test_support()
                                .cursor_pointer()
                                .text_color(p.accent)
                                .hover(|s| s.underline())
                                .child("替换链接")
                                .on_click(cx.listener({
                                    let item = item.clone();
                                    move |app, _, window, cx| {
                                        let input = cx.new(|cx| {
                                            InputState::new(window, cx)
                                                .placeholder("粘贴新的订阅链接")
                                        });
                                        input.update(cx, |state, cx| {
                                            state.set_masked(true, window, cx)
                                        });
                                        window.focus(&input.read(cx).focus_handle(cx), cx);
                                        app.subs.deferred_replacement = Some((
                                            item.line_index,
                                            item.original_url.clone(),
                                            input,
                                        ));
                                        cx.notify();
                                    }
                                })),
                        )
                        .into_any_element()
                };

                let mut row = v_flex()
                    .w_full()
                    .py_1p5()
                    .gap_2()
                    .border_t_1()
                    .border_color(p.border.opacity(0.6))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(p.fg_secondary)
                                    .truncate()
                                    .child(url_label),
                            )
                            .child(buttons),
                    );

                if is_editing {
                    if let Some((_, _, input)) = &self.subs.deferred_replacement {
                        row = row.child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .child(Input::new(input).mask_toggle())
                                .child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .text_xs()
                                        .child(
                                            div()
                                                .text_color(p.fg_muted)
                                                .child("确认后备份主配置并重启引擎下载；若仍失败会自动回滚。"),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_3()
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "deferred-cancel-{key}"
                                                        )))
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .text_color(p.fg_secondary)
                                                        .child("取消")
                                                        .on_click(cx.listener(|app, _, _, cx| {
                                                            app.subs.deferred_replacement = None;
                                                            cx.notify();
                                                        })),
                                                )
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "deferred-confirm-{key}"
                                                        )))
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .bg(p.accent)
                                                        .text_color(p.accent_fg)
                                                        .px_3()
                                                        .py_1p5()
                                                        .rounded_md()
                                                        .child("确认替换")
                                                        .on_click(cx.listener({
                                                            let item = item.clone();
                                                            let input = input.clone();
                                                            move |app, _, _, cx| {
                                                                let value = input
                                                                    .read(cx)
                                                                    .value()
                                                                    .trim()
                                                                    .to_string();
                                                                app.apply_deferred_change(
                                                                    item.clone(),
                                                                    Some(value),
                                                                    cx,
                                                                );
                                                            }
                                                        })),
                                                ),
                                        ),
                                ),
                        );
                    }
                }

                row.into_any_element()
            })
            .collect();

        Some(
            card(p)
                .p_3()
                .gap_2()
                .flex_shrink_0()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::CircleAlert)
                                .size(px(14.))
                                .text_color(p.warning),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.fg)
                                .child(format!("导入时暂缓的订阅（{} 个）", deferred.len())),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .child("原链接下载失败已暂时注释，主配置保持运行；可恢复或替换后自动下载启用。"),
                        ),
                )
                .child(
                    div()
                        .id("deferred-subs-scroll")
                        .w_full()
                        .max_h(px(180.))
                        .overflow_y_scrollbar()
                        .children(rows),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_topology_overview(
        &self,
        p: Palette,
        _now_ts: u64,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let proxy_sources: Vec<&ExternalResource> = self
            .external_resources
            .iter()
            .filter(|r| r.is_proxy_source())
            .collect();
        let rulesets: Vec<&ExternalResource> = self
            .external_resources
            .iter()
            .filter(|r| !r.is_proxy_source())
            .collect();

        let total_nodes: usize = proxy_sources.iter().filter_map(|r| r.item_count).sum();
        let total_rules: usize = rulesets.iter().filter_map(|r| r.item_count).sum();
        let total_hits: usize = rulesets.iter().map(|r| r.hit_count).sum();

        let mut failed_count = 0usize;
        let mut stale_count = 0usize;
        for r in &self.external_resources {
            match self.subs.effective_state(r, self.ext_loading) {
                ResourceSyncState::Failed { .. } => failed_count += 1,
                ResourceSyncState::Stale { .. } => stale_count += 1,
                _ => {}
            }
        }

        // Collect unique consumer policy groups referenced across proxy sources and rulesets
        let mut linked_groups: Vec<String> = Vec::new();
        for r in &self.external_resources {
            for g in &r.bound_policies {
                if !linked_groups.contains(g) {
                    linked_groups.push(g.clone());
                }
            }
        }

        // Compute distribution bar across bound policies (by hit count if available, else by ruleset count)
        let mut policy_weights: Vec<(String, usize)> = Vec::new();
        let use_hits = total_hits > 0;
        let mut map: HashMap<String, usize> = HashMap::new();
        for r in &rulesets {
            let pol = r
                .bound_policies
                .first()
                .cloned()
                .unwrap_or_else(|| "其他".to_string());
            let w = if use_hits {
                r.hit_count
            } else {
                r.item_count.unwrap_or(1).max(1)
            };
            *map.entry(pol).or_insert(0) += w;
        }
        for (k, v) in map {
            if v > 0 {
                policy_weights.push((k, v));
            }
        }
        policy_weights.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let total_weight: usize = policy_weights.iter().map(|(_, v)| *v).sum::<usize>().max(1);

        let selected_id = self.subs.selected_id.as_deref();
        let source_chips: Vec<AnyElement> = proxy_sources
            .iter()
            .take(2)
            .enumerate()
            .map(|(idx, r)| {
                let is_sel = selected_id == Some(r.id.as_str());
                let rid = r.id.clone();
                let st = self.subs.effective_state(r, self.ext_loading);
                let dot_col = state_color(&st, p);
                h_flex()
                    .id(SharedString::from(format!("topo-src-{idx}")))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .items_center()
                    .gap_1p5()
                    .max_w(px(238.))
                    .cursor_pointer()
                    .when(is_sel, |el| {
                        el.bg(p.accent_soft)
                            .border_color(p.accent.opacity(0.6))
                            .text_color(p.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!is_sel, |el| {
                        el.bg(p.surface_subtle)
                            .border_color(p.border)
                            .text_color(p.fg)
                            .hover(move |s| {
                                s.bg(p.surface_hover).border_color(p.accent.opacity(0.5))
                            })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_subscription_resource(rid.clone(), cx);
                    }))
                    .child(color_dot(dot_col, px(6.)))
                    .child(div().text_xs().truncate().child(r.title.clone()))
                    .when_some(r.item_count, |el, n| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .flex_shrink_0()
                                .child(format!("{n}")),
                        )
                    })
                    .into_any_element()
            })
            .collect();

        let extra_sources = proxy_sources.len().saturating_sub(2);

        let group_chips: Vec<AnyElement> = linked_groups
            .iter()
            .take(4)
            .enumerate()
            .map(|(idx, g)| {
                let gcol = p.group_color(g);
                let gid = g.clone();
                let is_builtin = g == "DIRECT" || g == "REJECT";
                h_flex()
                    .id(SharedString::from(format!("topo-grp-{idx}")))
                    .test_support()
                    .px_2()
                    .py_0p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(gcol.opacity(0.28))
                    .bg(gcol.opacity(0.10))
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .hover(move |s| s.bg(gcol.opacity(0.18)).border_color(gcol))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if is_builtin {
                            this.jump_to_routes_for_policy(
                                gid.clone(),
                                "拓扑概览".to_string(),
                                window,
                                cx,
                            );
                        } else {
                            this.jump_to_policy_group(gid.clone(), cx);
                        }
                    }))
                    .child(color_dot(gcol, px(5.)))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(gcol)
                            .child(g.clone()),
                    )
                    .into_any_element()
            })
            .collect();

        let extra_groups = linked_groups.len().saturating_sub(4);

        let bar_segments: Vec<AnyElement> = policy_weights
            .iter()
            .map(|(pol, weight)| {
                let ratio = (*weight as f32 / total_weight as f32).max(0.06);
                div()
                    .h_full()
                    .flex_grow(ratio)
                    .bg(p.group_color(pol))
                    .into_any_element()
            })
            .collect();

        let legend_items: Vec<AnyElement> = policy_weights
            .iter()
            .take(3)
            .map(|(pol, weight)| {
                let pct = ((*weight as f64 / total_weight as f64) * 100.0).round() as usize;
                let gcol = p.group_color(pol);
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(color_dot(gcol, px(6.)))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_secondary)
                            .child(pol.clone()),
                    )
                    .child(div().text_xs().text_color(p.fg_muted).child(if use_hits {
                        format!("{weight} · {pct}%")
                    } else {
                        format!("{pct}%")
                    }))
                    .into_any_element()
            })
            .collect();

        card(p)
            .px_4()
            .py_2()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child("外部资源拓扑与负载"),
                            )
                            .child(div().text_xs().text_color(p.fg_muted).child(format!(
                                "共 {total_nodes} 个可用节点 · {} 条规则",
                                format_compact_count(total_rules)
                            )))
                            .when(failed_count > 0, |el| {
                                el.child(
                                    h_flex()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(p.danger.opacity(0.13))
                                        .items_center()
                                        .gap_1()
                                        .child(color_dot(p.danger, px(5.)))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.danger)
                                                .child(format!("{failed_count} 项更新异常")),
                                        ),
                                )
                            })
                            .when(stale_count > 0, |el| {
                                el.child(
                                    h_flex()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(p.warning.opacity(0.14))
                                        .items_center()
                                        .gap_1()
                                        .child(color_dot(p.warning, px(5.)))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.warning)
                                                .child(format!("{stale_count} 项待更新")),
                                        ),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .id("subs-toggle-topology")
                            .test_support()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.subs.topology_expanded = !this.subs.topology_expanded;
                                cx.notify();
                            }))
                            .child(if self.subs.topology_expanded {
                                "收起概览"
                            } else {
                                "展开概览"
                            })
                            .child(
                                Icon::new(if self.subs.topology_expanded {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .size(px(12.))
                                .text_color(p.fg_muted),
                            ),
                    ),
            )
            .when(self.subs.topology_expanded, |el| {
                el.child(
                    h_flex()
                        .w_full()
                        .pt_1()
                        .border_t_1()
                        .border_color(p.border)
                        .items_center()
                        .gap_3()
                        // Stage 1: Proxy sources
                        .child(
                            v_flex()
                                .w(px(252.))
                                .flex_shrink_0()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Icon::new(IconName::Globe)
                                                .size(px(12.))
                                                .text_color(p.accent),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg_secondary)
                                                .child(format!("{} 个节点源", proxy_sources.len())),
                                        ),
                                )
                                .child(h_flex().flex_wrap().gap_1().children(source_chips).when(
                                    extra_sources > 0,
                                    |e| {
                                        e.child(
                                            div()
                                                .px_1p5()
                                                .py_1()
                                                .rounded_md()
                                                .bg(p.surface_subtle)
                                                .border_1()
                                                .border_color(p.border)
                                                .text_xs()
                                                .text_color(p.fg_muted)
                                                .child(format!("+{extra_sources}")),
                                        )
                                    },
                                )),
                        )
                        .child(
                            Icon::new(IconName::ArrowRight)
                                .size(px(13.))
                                .text_color(p.fg_muted.opacity(0.6)),
                        )
                        // Stage 2: Linked policy groups
                        .child(
                            v_flex()
                                .w(px(206.))
                                .flex_shrink_0()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Icon::new(IconName::LayoutDashboard)
                                                .size(px(12.))
                                                .text_color(p.violet),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg_secondary)
                                                .child(format!(
                                                    "{} 个关联策略组",
                                                    linked_groups.len()
                                                )),
                                        ),
                                )
                                .child(h_flex().flex_wrap().gap_1().children(group_chips).when(
                                    extra_groups > 0,
                                    |e| {
                                        e.child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_md()
                                                .bg(p.surface_subtle)
                                                .text_xs()
                                                .text_color(p.fg_muted)
                                                .child(format!("+{extra_groups}")),
                                        )
                                    },
                                )),
                        )
                        .child(
                            Icon::new(IconName::ArrowRight)
                                .size(px(13.))
                                .text_color(p.fg_muted.opacity(0.6)),
                        )
                        // Stage 3: RuleSet load & policy distribution bar
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1p5()
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_1p5()
                                                .child(
                                                    Icon::new(IconName::FileText)
                                                        .size(px(12.))
                                                        .text_color(p.teal),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(p.fg_secondary)
                                                        .child(format!(
                                                            "{} 个规则集",
                                                            rulesets.len()
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if use_hits {
                                                    p.accent
                                                } else {
                                                    p.fg_muted
                                                })
                                                .child(if use_hits {
                                                    format!("{total_hits} 次命中")
                                                } else {
                                                    format!(
                                                        "{} 条规则",
                                                        format_compact_count(total_rules)
                                                    )
                                                }),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .h(px(7.))
                                        .rounded_full()
                                        .bg(p.surface_subtle)
                                        .overflow_hidden()
                                        .gap(px(1.5))
                                        .children(bar_segments),
                                )
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .gap_x_3()
                                        .gap_y_0p5()
                                        .children(legend_items),
                                ),
                        ),
                )
            })
    }

}
