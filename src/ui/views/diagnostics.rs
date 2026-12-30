use super::*;

impl SurgePilotApp {
    pub(in crate::ui) fn render_diagnostics_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let is_diag_busy = self.diag.loading_query.is_some();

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
                        this.diag.input.update(cx, |inp, cx| {
                            inp.set_value(d.to_string(), window, cx);
                        });
                        this.run_diagnostics_for(d, cx);
                    }))
                    .child(d)
            })
            .collect();

        let history_cards: Vec<AnyElement> = if self.diag.history.is_empty() {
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
            self.diag.history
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
                    .p_5()
                    .pb(px(88.))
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
                                                Input::new(&self.diag.input).appearance(false),
                                            )),
                                    )
                                    .child(
                                        h_flex()
                                            .id("btn-run-diag")
                                            .h(px(38.))
                                            .px_4()
                                            .rounded_xl()
                                            .bg(p.primary_bg())
                                            .text_color(p.accent_fg)
                                            .items_center()
                                            .gap_1p5()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .shadow(p.accent_shadows())
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(p.primary_bg_hover()))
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
    // View 7: Final Config (expanded includes + merged local module rules)
    // -------------------------------------------------------------------------
    pub(in crate::ui) fn render_final_config_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_5()
                    .pb(px(88.))
                    .child(body),
            )
    }
}
