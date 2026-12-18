use super::style::{
    Palette, animated_panel, card, color_dot, spinning_icon, spring_chevron, spring_toggle_switch,
};
use super::*;
use crate::apps::InstalledApp;

fn rule_type_desc(rt: RuleType) -> &'static str {
    match rt {
        RuleType::DomainSuffix => "匹配该域名及所有子域名",
        RuleType::Domain => "仅精确匹配当前主机名",
        RuleType::DomainKeyword => "域名包含该关键字即命中",
        RuleType::ProcessName => "按本机 App 路径或进程名分流",
    }
}

fn rule_type_icon(rt: RuleType) -> IconName {
    match rt {
        RuleType::DomainSuffix => IconName::Globe,
        RuleType::Domain => IconName::Check,
        RuleType::DomainKeyword => IconName::Search,
        RuleType::ProcessName => IconName::Cpu,
    }
}

fn bundle_icon(id: &str) -> IconName {
    match id {
        "claude" | "openai" | "gemini" => IconName::Bot,
        "github" => IconName::Github,
        "cursor" => IconName::SquareTerminal,
        _ => IconName::Star,
    }
}

fn format_rule_preview(rt: RuleType, raw_value: &str, group: &str, extra_flags: &str) -> String {
    let clean = normalize_input(raw_value, rt);
    let val_display = if clean.is_empty() {
        match rt {
            RuleType::DomainSuffix => "example.com".to_string(),
            RuleType::Domain => "api.example.com".to_string(),
            RuleType::DomainKeyword => "keyword".to_string(),
            RuleType::ProcessName => "/Applications/App.app/".to_string(),
        }
    } else if rt.is_app() && clean.contains(' ') {
        format!("\"{clean}\"")
    } else {
        clean
    };
    let grp = if group.is_empty() {
        "选择策略组"
    } else {
        group
    };
    let mut line = format!("{},{},{}", rt.as_surge_keyword(), val_display, grp);
    let flags = extra_flags.trim();
    if !flags.is_empty() {
        line.push(',');
        line.push_str(flags);
    }
    line
}

impl SurgePilotApp {
    pub(super) fn render_routes_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);

        let raw_query = self.search_input.read(cx).value().trim().to_string();
        let clean_query = normalize_input(&raw_query, self.new_rule_type);
        let current_override = self
            .workspace
            .find_active_override(&clean_query, self.new_rule_type)
            .cloned();

        // Segmented control for RuleType in Spotlight Search
        let type_segments: Vec<_> = [
            RuleType::DomainSuffix,
            RuleType::Domain,
            RuleType::DomainKeyword,
            RuleType::ProcessName,
        ]
        .into_iter()
        .map(|rt| {
            let active = self.new_rule_type == rt;
            div()
                .id(SharedString::from(format!("seg-{}", rt.as_surge_keyword())))
                .px_2p5()
                .py_1()
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .when(active, |el| {
                    el.bg(p.surface)
                        .text_color(p.fg)
                        .font_weight(FontWeight::SEMIBOLD)
                        .shadow(p.subtle_shadows())
                })
                .when(!active, |el| {
                    el.text_color(p.fg_muted)
                        .hover(move |s| s.text_color(p.fg).bg(p.surface.opacity(0.6)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.new_rule_type = rt;
                    if rt == RuleType::ProcessName {
                        this.ensure_apps_scanned(cx);
                    } else {
                        let q = this.search_input.read(cx).value().to_string();
                        this.schedule_live_explain(&q, cx);
                    }
                    cx.notify();
                }))
                .child(rt.short_label())
        })
        .collect();

        // Service Bundles Strip
        let bundle_chips: Vec<_> = SERVICE_BUNDLES
            .iter()
            .map(|b| {
                let active = self.selected_bundle_id == Some(b.id);
                let bid = b.id;
                h_flex()
                    .id(SharedString::from(format!("bundle-{bid}")))
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .cursor_pointer()
                    .when(active, |el| {
                        el.bg(p.accent_soft)
                            .border_color(p.accent)
                            .text_color(p.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |el| {
                        el.bg(p.surface_subtle)
                            .border_color(p.border)
                            .text_color(p.fg_secondary)
                            .hover(move |s| {
                                s.bg(p.surface_hover)
                                    .text_color(p.fg)
                                    .border_color(p.accent.opacity(0.5))
                            })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_bundle_id = if this.selected_bundle_id == Some(bid) {
                            None
                        } else {
                            this.bundle_seq = this.bundle_seq.wrapping_add(1);
                            Some(bid)
                        };
                        cx.notify();
                    }))
                    .child(
                        Icon::new(bundle_icon(bid))
                            .size(px(12.))
                            .text_color(if active { p.accent } else { p.fg_muted }),
                    )
                    .child(b.name)
            })
            .collect();

        let bundle_drawer = self.selected_bundle_id.and_then(|bid| {
            let bundle = SERVICE_BUNDLES.iter().find(|b| b.id == bid)?;
            let pills: Vec<_> = self
                .workspace
                .groups
                .iter()
                .map(|g| {
                    let gid = g.id.clone();
                    let gcol = p.group_color(&g.id);
                    h_flex()
                        .id(SharedString::from(format!("b-assign-{bid}-{}", g.id)))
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
                            s.bg(gcol.opacity(0.14)).border_color(gcol).text_color(gcol)
                        })
                        .active(move |s| s.bg(gcol.opacity(0.22)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_bundle(bid, gid.clone(), cx);
                        }))
                        .child(color_dot(gcol, px(7.)))
                        .child(format!("归入 {}", g.label))
                })
                .collect();

            Some(animated_panel(
                SharedString::from(format!("bundle-drawer-{}", self.bundle_seq)),
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_3p5()
                    .gap_2p5()
                    .rounded_xl()
                    .bg(p.surface_subtle)
                    .border_1()
                    .border_color(p.accent.opacity(0.24))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                Icon::new(bundle_icon(bid))
                                                    .size(px(14.))
                                                    .text_color(p.accent),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child(format!("一键归类：{}", bundle.name)),
                                            ),
                                    )
                                    .child(div().text_xs().text_color(p.fg_muted).child(format!(
                                        "包含 {} 条规则（{}）· 点击下方策略组立即批量写入",
                                        bundle.rules.len(),
                                        bundle.desc
                                    ))),
                            )
                            .child(
                                div()
                                    .id("close-bundle")
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.selected_bundle_id = None;
                                        cx.notify();
                                    }))
                                    .child("收起"),
                            ),
                    )
                    .child(h_flex().flex_wrap().gap_1p5().children(pills)),
            ))
        });

        let composer_drawer = if self.composer_open {
            Some(self.render_composer_drawer(p, cx).into_any_element())
        } else {
            None
        };

        let lookup_card = if !clean_query.is_empty() {
            Some(
                self.render_lookup_card(&clean_query, current_override.as_ref(), p, cx)
                    .into_any_element(),
            )
        } else {
            None
        };

        let app_picker = if self.new_rule_type == RuleType::ProcessName && !self.composer_open {
            Some(
                self.render_app_picker(&raw_query, false, p, cx)
                    .into_any_element(),
            )
        } else {
            None
        };

        // Inline Policy Group Filter Bar
        let mut group_filter_pills: Vec<AnyElement> = Vec::new();
        let all_sel = self.filter_group_id.is_none();
        group_filter_pills.push(
            div()
                .id("rf-all")
                .px_2p5()
                .py_1()
                .rounded_full()
                .border_1()
                .text_xs()
                .cursor_pointer()
                .when(all_sel, |el| {
                    el.bg(p.accent)
                        .border_color(p.accent)
                        .text_color(p.accent_fg)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!all_sel, |el| {
                    el.bg(p.surface)
                        .border_color(p.border_strong)
                        .text_color(p.fg_secondary)
                        .hover(move |s| {
                            s.bg(p.surface_hover)
                                .text_color(p.fg)
                                .border_color(p.accent)
                        })
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.filter_group_id = None;
                    cx.notify();
                }))
                .child(format!("全部 ({})", self.workspace.rules.len()))
                .into_any_element(),
        );

        for (idx, g) in self.workspace.groups.iter().enumerate() {
            let cnt = self
                .workspace
                .rules
                .iter()
                .filter(|r| r.group == g.id)
                .count();
            let sel = self.filter_group_id.as_deref() == Some(g.id.as_str());
            let gid = g.id.clone();
            let gcol = p.group_color(&g.id);
            group_filter_pills.push(
                h_flex()
                    .id(SharedString::from(format!("rf-grp-{idx}")))
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .cursor_pointer()
                    .when(sel, |el| {
                        el.bg(gcol.opacity(0.15))
                            .border_color(gcol)
                            .text_color(gcol)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!sel, |el| {
                        el.bg(p.surface)
                            .border_color(p.border)
                            .text_color(if cnt > 0 { p.fg } else { p.fg_muted })
                            .hover(move |s| s.bg(p.surface_hover).border_color(gcol.opacity(0.7)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filter_group_id =
                            if this.filter_group_id.as_deref() == Some(gid.as_str()) {
                                None
                            } else {
                                Some(gid.clone())
                            };
                        cx.notify();
                    }))
                    .child(color_dot(
                        if cnt > 0 || sel {
                            gcol
                        } else {
                            p.fg_muted.opacity(0.4)
                        },
                        px(6.),
                    ))
                    .child(format!("{} ({cnt})", g.label))
                    .into_any_element(),
            );
        }

        let q_lower = if clean_query.is_empty() {
            raw_query.to_lowercase()
        } else {
            clean_query.to_lowercase()
        };
        let filtered_rules: Vec<&OverrideRule> = self
            .workspace
            .rules
            .iter()
            .filter(|r| {
                if let Some(ref gid) = self.filter_group_id {
                    if r.group != *gid {
                        return false;
                    }
                }
                match self.kind_filter {
                    RuleKindFilter::AppsOnly if !r.rule_type.is_app() => return false,
                    RuleKindFilter::DomainsOnly if r.rule_type.is_app() => return false,
                    _ => {}
                }
                if !q_lower.is_empty() {
                    let hay = format!("{} {} {}", r.value, r.group, r.note).to_lowercase();
                    if !hay.contains(&q_lower)
                        && current_override.as_ref().map(|x| x.id) != Some(r.id)
                    {
                        return false;
                    }
                }
                true
            })
            .collect();

        let filtered_count = filtered_rules.len();
        let has_filters = self.filter_group_id.is_some() || self.kind_filter != RuleKindFilter::All;

        let rules_body: Vec<AnyElement> = if filtered_rules.is_empty() {
            let prefill_val = if !clean_query.is_empty() {
                clean_query.clone()
            } else {
                raw_query.clone()
            };
            let prefill_rt = self.new_rule_type;
            vec![
                v_flex()
                    .w_full()
                    .py_10()
                    .px_6()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .w(px(44.))
                            .h(px(44.))
                            .rounded_full()
                            .bg(p.surface_subtle)
                            .border_1()
                            .border_color(p.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::Network)
                                    .size(px(20.))
                                    .text_color(p.fg_muted),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child(if !raw_query.is_empty() {
                                format!(
                                    "个人专属规则（{} 条）中未包含「{}」",
                                    self.workspace.rules.len(),
                                    raw_query
                                )
                            } else {
                                "当前筛选条件下暂无规则".to_string()
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child(if !raw_query.is_empty() {
                                "若该域名已命中外部规则集（如 ChinaMax.list），上方已展示 Surge 实际去向；如需自定义覆写，可一键新建规则"
                            } else {
                                "试试切换策略组筛选条件，或点击右上角「＋ 新增规则」创建新分流规则"
                            }),
                    )
                    .child(
                        h_flex()
                            .pt_1()
                            .gap_2()
                            .when(!prefill_val.is_empty(), |el| {
                                let pv = prefill_val.clone();
                                el.child(
                                    h_flex()
                                        .id("empty-add-rule")
                                        .px_3p5()
                                        .py_1p5()
                                        .rounded_lg()
                                        .bg(p.primary_gradient())
                                        .text_color(p.accent_fg)
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .cursor_pointer()
                                        .shadow(p.accent_shadows())
                                        .hover(move |s| s.bg(p.primary_gradient_hover()))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_composer_with(
                                                pv.clone(),
                                                prefill_rt,
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child(
                                            Icon::new(IconName::Plus)
                                                .size(px(13.))
                                                .text_color(p.accent_fg),
                                        )
                                        .child(format!("为「{prefill_val}」新建专属规则")),
                                )
                            })
                            .when(has_filters, |el| {
                                el.child(
                                    div()
                                        .id("empty-reset-filter")
                                        .px_3()
                                        .py_1p5()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface)
                                        .text_xs()
                                        .text_color(p.fg)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(p.surface_hover))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.filter_group_id = None;
                                            this.kind_filter = RuleKindFilter::All;
                                            cx.notify();
                                        }))
                                        .child("重置筛选"),
                                )
                            }),
                    )
                    .into_any_element(),
            ]
        } else {
            filtered_rules
                .into_iter()
                .map(|r| self.render_rule_row(r, p, cx).into_any_element())
                .collect()
        };

        let kind_pills: Vec<_> = [
            (RuleKindFilter::All, "全部"),
            (RuleKindFilter::AppsOnly, "仅 App"),
            (RuleKindFilter::DomainsOnly, "仅域名"),
        ]
        .into_iter()
        .map(|(kf, label)| {
            let active = self.kind_filter == kf;
            div()
                .id(SharedString::from(format!("kf-{label}")))
                .px_2p5()
                .py_1()
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .when(active, |el| {
                    el.bg(p.surface)
                        .text_color(p.fg)
                        .font_weight(FontWeight::SEMIBOLD)
                        .shadow(p.subtle_shadows())
                })
                .when(!active, |el| {
                    el.text_color(p.fg_muted).hover(move |s| s.text_color(p.fg))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.kind_filter = kf;
                    cx.notify();
                }))
                .child(label)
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
                    .gap_4()
                    // Dedicated Animated Rule Composer Drawer (when opened)
                    .children(composer_drawer)
                    // Spotlight Search + Live Resolution Card
                    .child(
                        card(p)
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3p5()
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
                                            .border_color(if !raw_query.is_empty() {
                                                p.accent.opacity(0.55)
                                            } else {
                                                p.border_strong
                                            })
                                            .bg(p.surface_subtle)
                                            .child(
                                                Icon::new(IconName::Search)
                                                    .size(px(15.))
                                                    .text_color(if !raw_query.is_empty() {
                                                        p.accent
                                                    } else {
                                                        p.fg_muted
                                                    }),
                                            )
                                            .child(
                                                div().flex_1().child(
                                                    Input::new(&self.search_input)
                                                        .appearance(false),
                                                ),
                                            )
                                            .when(!raw_query.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .id("reset-search")
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .bg(p.surface)
                                                        .border_1()
                                                        .border_color(p.border)
                                                        .text_xs()
                                                        .text_color(p.fg_muted)
                                                        .cursor_pointer()
                                                        .hover(move |s| {
                                                            s.text_color(p.fg)
                                                                .border_color(p.border_strong)
                                                        })
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.filter_group_id = None;
                                                                this.kind_filter =
                                                                    RuleKindFilter::All;
                                                                this.selected_bundle_id = None;
                                                                this.new_rule_type =
                                                                    RuleType::DomainSuffix;
                                                                this.diag_loading_query = None;
                                                                this.search_input.update(
                                                                    cx,
                                                                    |input, cx| {
                                                                        input.set_value(
                                                                            "", window, cx,
                                                                        )
                                                                    },
                                                                );
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child("清空"),
                                                )
                                            }),
                                    )
                                    .child(
                                        h_flex()
                                            .h(px(38.))
                                            .items_center()
                                            .p_1()
                                            .gap_0p5()
                                            .rounded_xl()
                                            .bg(p.surface_subtle)
                                            .border_1()
                                            .border_color(p.border)
                                            .children(type_segments),
                                    ),
                            )
                            .when(raw_query.is_empty(), |el| {
                                el.child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .flex_wrap()
                                        .gap_2()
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
                                                        .child("常用服务包"),
                                                )
                                                .children(bundle_chips),
                                        )
                                        .when(!self.composer_open, |el| {
                                            el.child(
                                                h_flex()
                                                    .id("inline-open-composer")
                                                    .px_2p5()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .bg(p.accent_soft)
                                                    .border_1()
                                                    .border_color(p.accent.opacity(0.25))
                                                    .items_center()
                                                    .gap_1()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.accent)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.bg(p.accent.opacity(0.18))
                                                            .border_color(p.accent)
                                                    })
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.open_composer(window, cx);
                                                    }))
                                                    .child(
                                                        Icon::new(IconName::Plus)
                                                            .size(px(12.))
                                                            .text_color(p.accent),
                                                    )
                                                    .child("向导式新增规则"),
                                            )
                                        }),
                                )
                            })
                            .when(raw_query.is_empty(), |el| el.children(bundle_drawer))
                            .when(!raw_query.is_empty() && clean_query.is_empty(), |el| {
                                el.child(
                                    h_flex()
                                        .px_3()
                                        .py_2()
                                        .rounded_lg()
                                        .bg(p.surface_subtle)
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            Icon::new(IconName::Info)
                                                .size(px(13.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(div().text_xs().text_color(p.fg_muted).child(
                                            "当前仅作列表搜索 · 输入完整域名（如 baidu.com）可查 Surge 真实命中，或切到「App 进程」挑选本机 App",
                                        )),
                                )
                            })
                            .children(lookup_card)
                            .children(app_picker),
                    )
                    // Elevated Filter Bar + Rules List Card
                    .child(
                        card(p)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                v_flex()
                                    .w_full()
                                    .px_4()
                                    .py_3p5()
                                    .gap_3()
                                    .border_b_1()
                                    .border_color(p.border)
                                    .bg(p.surface_subtle)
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
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(p.fg)
                                                            .child("个人专属规则"),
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
                                                            .child(if filtered_count
                                                                == self.workspace.rules.len()
                                                            {
                                                                format!("{filtered_count} 条")
                                                            } else {
                                                                format!(
                                                                    "{filtered_count} / {} 条",
                                                                    self.workspace.rules.len()
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(p.fg_muted)
                                                            .child("优先于外部规则集生效"),
                                                    ),
                                            )
                                            .child(
                                                h_flex()
                                                    .p_0p5()
                                                    .gap_0p5()
                                                    .rounded_lg()
                                                    .bg(p.canvas)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .children(kind_pills),
                                            ),
                                    )
                                    .child(
                                        h_flex().flex_wrap().gap_1p5().children(group_filter_pills),
                                    ),
                            )
                            .children(rules_body),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // Dedicated 3-Step Rule Composer Drawer
    // -------------------------------------------------------------------------
    fn render_composer_drawer(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let mono = cx.theme().mono_font_family.clone();
        let val_text = self.composer_value_input.read(cx).value().to_string();
        let clean_val = normalize_input(&val_text, self.composer_type);
        let preview_line = format_rule_preview(
            self.composer_type,
            &val_text,
            &self.composer_group,
            &self.composer_flags,
        );
        let can_submit = !clean_val.is_empty() && !self.composer_group.is_empty() && !self.busy;

        let step_badge = |num: &'static str, done: bool| {
            div()
                .w(px(20.))
                .h(px(20.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .bg(if done { p.success } else { p.accent })
                .text_color(p.accent_fg)
                .child(if done { "✓" } else { num })
        };

        let type_cards: Vec<_> = [
            RuleType::DomainSuffix,
            RuleType::Domain,
            RuleType::DomainKeyword,
            RuleType::ProcessName,
        ]
        .into_iter()
        .map(|rt| {
            let active = self.composer_type == rt;
            let rcol = p.rule_type_color(rt);
            v_flex()
                .id(SharedString::from(format!(
                    "comp-type-{}",
                    rt.as_surge_keyword()
                )))
                .flex_1()
                .min_w(px(140.))
                .px_3()
                .py_2()
                .gap_0p5()
                .rounded_xl()
                .border_1()
                .cursor_pointer()
                .when(active, |el| {
                    el.bg(rcol.opacity(0.10))
                        .border_color(rcol)
                        .shadow(p.subtle_shadows())
                })
                .when(!active, |el| {
                    el.bg(p.surface)
                        .border_color(p.border)
                        .hover(move |s| s.bg(p.surface_hover).border_color(rcol.opacity(0.55)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_composer_type(rt, cx);
                }))
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Icon::new(rule_type_icon(rt))
                                        .size(px(13.))
                                        .text_color(if active { rcol } else { p.fg_muted }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if active { rcol } else { p.fg })
                                        .child(rt.short_label()),
                                ),
                        )
                        .when(active, |el| {
                            el.child(Icon::new(IconName::Check).size(px(12.)).text_color(rcol))
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .child(rule_type_desc(rt)),
                )
        })
        .collect();

        let group_cards: Vec<_> = self
            .workspace
            .groups
            .iter()
            .map(|g| {
                let active = self.composer_group == g.id;
                let gid = g.id.clone();
                let gcol = p.group_color(&g.id);
                h_flex()
                    .id(SharedString::from(format!("comp-grp-{}", g.id)))
                    .px_3()
                    .py_1p5()
                    .rounded_xl()
                    .border_1()
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .when(active, |el| {
                        el.bg(gcol.opacity(0.14))
                            .border_color(gcol)
                            .shadow(p.subtle_shadows())
                    })
                    .when(!active, |el| {
                        el.bg(p.surface)
                            .border_color(p.border)
                            .hover(move |s| s.bg(p.surface_hover).border_color(gcol.opacity(0.6)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.composer_group = gid.clone();
                        this.composer_error = None;
                        cx.notify();
                    }))
                    .child(color_dot(gcol, px(8.)))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active { gcol } else { p.fg })
                            .child(g.label.clone()),
                    )
                    .when(
                        !g.selected_node.is_empty() && g.id != "DIRECT" && g.id != "REJECT",
                        |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .max_w(px(120.))
                                    .truncate()
                                    .child(format!("· {}", g.selected_node)),
                            )
                        },
                    )
                    .when(active, |el| {
                        el.child(Icon::new(IconName::Check).size(px(12.)).text_color(gcol))
                    })
            })
            .collect();

        let flag_name = if self.composer_type.is_app() {
            "include-children"
        } else {
            "extended-matching"
        };
        let flag_active = rule_has_flag(&self.composer_flags, flag_name);
        let flag_hint = if self.composer_type.is_app() {
            "同时匹配 App 拉起的子进程（如浏览器或 Electron 联网进程）"
        } else {
            "同时按 TLS SNI / HTTP Host 匹配，避免直连 IP 时规则漏掉（推荐开启）"
        };

        let composer_app_picker = if self.composer_type == RuleType::ProcessName {
            Some(
                self.render_app_picker(&val_text, true, p, cx)
                    .into_any_element(),
            )
        } else {
            None
        };

        animated_panel(
            SharedString::from(format!("composer-drawer-{}", self.composer_seq)),
            card(p)
                .border_color(p.accent.opacity(0.35))
                .overflow_hidden()
                .flex()
                .flex_col()
                // Gradient header strip
                .child(
                    h_flex()
                        .w_full()
                        .px_4()
                        .py_3()
                        .bg(p.composer_gradient())
                        .border_b_1()
                        .border_color(p.border)
                        .justify_between()
                        .items_center()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2p5()
                                .child(
                                    div()
                                        .w(px(28.))
                                        .h(px(28.))
                                        .rounded_lg()
                                        .bg(p.primary_gradient())
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::Plus)
                                                .size(px(15.))
                                                .text_color(p.accent_fg),
                                        ),
                                )
                                .child(
                                    v_flex()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(p.fg)
                                                .child("新建分流规则"),
                                        )
                                        .child(div().text_xs().text_color(p.fg_muted).child(
                                            "三步完成配置 · 写入前实时预览规则语法，自动备份并校验",
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id("close-composer")
                                .w(px(28.))
                                .h(px(28.))
                                .rounded_lg()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(p.fg_muted)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.composer_open = false;
                                    this.composer_error = None;
                                    cx.notify();
                                }))
                                .child(Icon::new(IconName::Close).size(px(14.))),
                        ),
                )
                // Body
                .child(
                    v_flex()
                        .w_full()
                        .p_4()
                        .gap_4()
                        // Step 1
                        .child(
                            v_flex()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .child(step_badge("1", !clean_val.is_empty()))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child("选择匹配类型并填写目标"),
                                        )
                                        .child(div().text_xs().text_color(p.fg_muted).child(
                                            match self.composer_type {
                                                RuleType::DomainSuffix => {
                                                    "例如 baidu.com、github.com"
                                                }
                                                RuleType::Domain => "例如 api.openai.com",
                                                RuleType::DomainKeyword => "例如 google、openai",
                                                RuleType::ProcessName => {
                                                    "可直接从下方本机 App 列表点选，无需手敲"
                                                }
                                            },
                                        )),
                                )
                                .child(h_flex().w_full().flex_wrap().gap_2().children(type_cards))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .h(px(36.))
                                        .items_center()
                                        .gap_1()
                                        .pl_3()
                                        .pr_2()
                                        .rounded_xl()
                                        .border_1()
                                        .border_color(if !clean_val.is_empty() {
                                            p.accent.opacity(0.6)
                                        } else {
                                            p.border_strong
                                        })
                                        .bg(p.surface_subtle)
                                        .child(
                                            Icon::new(rule_type_icon(self.composer_type))
                                                .size(px(14.))
                                                .text_color(p.rule_type_color(self.composer_type)),
                                        )
                                        .child(
                                            div().flex_1().child(
                                                Input::new(&self.composer_value_input)
                                                    .appearance(false),
                                            ),
                                        )
                                        .when(!clean_val.is_empty(), |el| {
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(p.success.opacity(0.14))
                                                    .text_color(p.success)
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child("格式有效"),
                                            )
                                        }),
                                )
                                .children(composer_app_picker),
                        )
                        // Step 2
                        .child(
                            v_flex()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .child(step_badge("2", !self.composer_group.is_empty()))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child("选择目标策略组"),
                                        ),
                                )
                                .child(h_flex().flex_wrap().gap_1p5().children(group_cards)),
                        )
                        // Step 3
                        .child(
                            v_flex()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .child(step_badge("3", can_submit))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child("附加参数、备注与语法预览"),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .flex_wrap()
                                        .gap_2p5()
                                        .child(
                                            h_flex()
                                                .id("comp-flag-toggle")
                                                .px_2p5()
                                                .py_1()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(if flag_active {
                                                    p.accent
                                                } else {
                                                    p.border_strong
                                                })
                                                .bg(if flag_active {
                                                    p.accent_soft
                                                } else {
                                                    p.surface
                                                })
                                                .items_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if flag_active {
                                                    p.accent
                                                } else {
                                                    p.fg_secondary
                                                })
                                                .cursor_pointer()
                                                .hover(move |s| s.border_color(p.accent))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let next = !rule_has_flag(
                                                        &this.composer_flags,
                                                        flag_name,
                                                    );
                                                    this.composer_flags = set_rule_flag(
                                                        &this.composer_flags,
                                                        flag_name,
                                                        next,
                                                    );
                                                    cx.notify();
                                                }))
                                                .child(if flag_active {
                                                    format!("✓ {flag_name}")
                                                } else {
                                                    format!("＋ {flag_name}")
                                                }),
                                        )
                                        .child(
                                            div().text_xs().text_color(p.fg_muted).child(flag_hint),
                                        ),
                                )
                                .child(
                                    h_flex().w_full().gap_2p5().items_center().child(
                                        h_flex()
                                            .flex_1()
                                            .h(px(34.))
                                            .items_center()
                                            .px_2()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .bg(p.surface_subtle)
                                            .child(
                                                div().flex_1().child(
                                                    Input::new(&self.composer_note_input)
                                                        .appearance(false),
                                                ),
                                            ),
                                    ),
                                )
                                // Live syntax preview
                                .child(
                                    h_flex()
                                        .w_full()
                                        .px_3()
                                        .py_2()
                                        .rounded_lg()
                                        .bg(p.canvas)
                                        .border_1()
                                        .border_color(p.border)
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_2()
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .bg(p.surface)
                                                        .border_1()
                                                        .border_color(p.border)
                                                        .text_color(p.fg_muted)
                                                        .flex_shrink_0()
                                                        .child("将写入规则"),
                                                )
                                                .child(
                                                    div()
                                                        .font_family(mono)
                                                        .text_xs()
                                                        .text_color(if can_submit {
                                                            p.fg
                                                        } else {
                                                            p.fg_muted
                                                        })
                                                        .truncate()
                                                        .child(preview_line),
                                                ),
                                        ),
                                ),
                        )
                        .when_some(self.composer_error.clone(), |el, err| {
                            el.child(
                                h_flex()
                                    .px_3()
                                    .py_2()
                                    .rounded_lg()
                                    .bg(p.danger.opacity(0.12))
                                    .border_1()
                                    .border_color(p.danger.opacity(0.25))
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        Icon::new(IconName::CircleAlert)
                                            .size(px(13.))
                                            .text_color(p.danger),
                                    )
                                    .child(div().text_xs().text_color(p.danger).child(err)),
                            )
                        })
                        // Actions
                        .child(
                            h_flex()
                                .w_full()
                                .pt_1()
                                .justify_between()
                                .items_center()
                                .child(div().text_xs().text_color(p.fg_muted).child(
                                    "回车或点击右侧按钮即可保存；随时可通过顶部「撤销」一键回退",
                                ))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            div()
                                                .id("comp-cancel")
                                                .px_3p5()
                                                .py_1p5()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(p.border_strong)
                                                .bg(p.surface)
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg_secondary)
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(p.surface_hover).text_color(p.fg)
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.composer_open = false;
                                                    this.composer_error = None;
                                                    cx.notify();
                                                }))
                                                .child("取消"),
                                        )
                                        .child(
                                            h_flex()
                                                .id("comp-submit")
                                                .px_4()
                                                .py_1p5()
                                                .rounded_lg()
                                                .items_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .when(can_submit, |el| {
                                                    el.bg(p.primary_gradient())
                                                        .text_color(p.accent_fg)
                                                        .shadow(p.accent_shadows())
                                                        .cursor_pointer()
                                                        .hover(move |s| {
                                                            s.bg(p.primary_gradient_hover())
                                                        })
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.submit_composer(window, cx);
                                                            },
                                                        ))
                                                })
                                                .when(!can_submit, |el| {
                                                    el.bg(p.surface_subtle)
                                                        .border_1()
                                                        .border_color(p.border)
                                                        .text_color(p.fg_muted)
                                                        .opacity(0.7)
                                                })
                                                .child(
                                                    Icon::new(IconName::Check)
                                                        .size(px(13.))
                                                        .text_color(if can_submit {
                                                            p.accent_fg
                                                        } else {
                                                            p.fg_muted
                                                        }),
                                                )
                                                .child(if self.workspace.is_draft_mode {
                                                    "保存到草稿"
                                                } else {
                                                    "添加并立即生效"
                                                }),
                                        ),
                                ),
                        ),
                ),
        )
    }

    // -------------------------------------------------------------------------
    // Smart Lookup & Live Surge Resolution Card (Fixes baidu.com / ChinaMax.list!)
    // -------------------------------------------------------------------------
    fn render_lookup_card(
        &self,
        clean_query: &str,
        current_override: Option<&OverrideRule>,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let query_owned = clean_query.to_string();
        let query_for_test = query_owned.clone();
        let query_for_composer = query_owned.clone();
        let rt_for_composer = self.new_rule_type;
        let is_loading_live = !self.new_rule_type.is_app()
            && self
                .diag_loading_query
                .as_deref()
                .is_some_and(|q| q.eq_ignore_ascii_case(clean_query));
        let last_explain = self
            .diag_history
            .iter()
            .find(|r| r.query.eq_ignore_ascii_case(clean_query));

        let matched_group_id = current_override.map(|r| r.group.clone());
        let has_local = current_override.is_some();

        // Determine truthful, unambiguous top status badge
        let (badge_text, badge_color, badge_icon): (String, Hsla, IconName) =
            if let Some(r) = current_override {
                (
                    format!(
                        "已配置专属规则 · {} → {}",
                        r.value,
                        self.workspace.group_label(&r.group)
                    ),
                    p.accent,
                    IconName::CircleCheck,
                )
            } else if let Some(exp) = last_explain {
                if exp.is_ruleset_match() {
                    let rs = if !exp.ruleset_name.is_empty() {
                        exp.ruleset_name.as_str()
                    } else {
                        "外部规则集"
                    };
                    (
                        format!("已命中外部规则集 · {rs} → {}", exp.policy_group),
                        p.success,
                        IconName::CircleCheck,
                    )
                } else if exp.is_final_fallback() {
                    (
                        format!("未命中专属或规则集 · 默认兜底 FINAL → {}", exp.policy_group),
                        p.warning,
                        IconName::CircleAlert,
                    )
                } else {
                    (
                        format!(
                            "已由配置命中 · {} → {}",
                            exp.display_rule(),
                            exp.policy_group
                        ),
                        p.info,
                        IconName::Info,
                    )
                }
            } else if is_loading_live {
                (
                    "正在查询 Surge 线上实际命中…".to_string(),
                    p.accent,
                    IconName::LoaderCircle,
                )
            } else if self.new_rule_type.is_app() {
                (
                    "本地暂无此 App 专属规则 · 点下方策略组直接新增".to_string(),
                    p.violet,
                    IconName::Cpu,
                )
            } else {
                (
                    "本地暂无专属规则 · 可查线上命中或选策略组新增".to_string(),
                    p.fg_muted,
                    IconName::Info,
                )
            };

        let group_pills: Vec<_> = self
            .workspace
            .groups
            .iter()
            .map(|g| {
                let is_selected = matched_group_id.as_deref() == Some(g.id.as_str());
                let gid = g.id.clone();
                let gcol = p.group_color(&g.id);
                h_flex()
                    .id(SharedString::from(format!("assign-{}", g.id)))
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .border_1()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .cursor_pointer()
                    .when(is_selected, |el| {
                        el.bg(gcol)
                            .border_color(gcol)
                            .text_color(p.accent_fg)
                            .font_weight(FontWeight::SEMIBOLD)
                            .hover(move |s| s.bg(gcol.opacity(0.88)))
                    })
                    .when(!is_selected, |el| {
                        el.bg(p.surface)
                            .border_color(p.border_strong)
                            .text_color(p.fg)
                            .font_weight(FontWeight::MEDIUM)
                            .hover(move |s| {
                                s.bg(gcol.opacity(0.12)).border_color(gcol).text_color(gcol)
                            })
                            .active(move |s| s.bg(gcol.opacity(0.20)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.assign_query_to_group(gid.clone(), cx);
                    }))
                    .when(!is_selected, |el| el.child(color_dot(gcol, px(6.))))
                    .child(if is_selected {
                        g.label.clone()
                    } else if has_local {
                        g.label.clone()
                    } else {
                        format!("＋ {}", g.label)
                    })
                    .when(is_selected && !g.selected_node.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .opacity(0.85)
                                .max_w(px(110.))
                                .truncate()
                                .child(format!("· {}", g.selected_node)),
                        )
                    })
                    .when(is_selected, |el| {
                        el.child(
                            Icon::new(IconName::Check)
                                .size(px(12.))
                                .text_color(p.accent_fg),
                        )
                    })
            })
            .collect();

        let matched_rule_edit_id = current_override.map(|r| r.id);

        animated_panel(
            SharedString::from(format!("lookup-card-{clean_query}")),
            v_flex()
                .w_full()
                .flex_shrink_0()
                .p_3p5()
                .gap_3()
                .rounded_xl()
                .bg(p.surface_subtle)
                .border_1()
                .border_color(badge_color.opacity(0.32))
                // Top row: query + truthful match status badge
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(p.fg)
                                        .child(query_owned.clone()),
                                )
                                .child(
                                    h_flex()
                                        .px_2p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(badge_color.opacity(0.13))
                                        .border_1()
                                        .border_color(badge_color.opacity(0.25))
                                        .items_center()
                                        .gap_1()
                                        .when(is_loading_live && last_explain.is_none(), |el| {
                                            el.child(spinning_icon(
                                                "lookup-badge-spin",
                                                px(11.),
                                                badge_color,
                                            ))
                                        })
                                        .when(!(is_loading_live && last_explain.is_none()), |el| {
                                            el.child(
                                                Icon::new(badge_icon)
                                                    .size(px(12.))
                                                    .text_color(badge_color),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(badge_color)
                                                .child(badge_text),
                                        ),
                                ),
                        )
                        .when(!self.new_rule_type.is_app() && self.surge_cli_ready, |el| {
                            el.child(
                                h_flex()
                                    .id("check-route")
                                    .px_2p5()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border)
                                    .bg(p.surface)
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(p.accent)
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(p.accent_soft).border_color(p.accent.opacity(0.5))
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.run_diagnostics_for(&query_for_test, cx);
                                    }))
                                    .when(is_loading_live, |el| {
                                        el.child(spinning_icon(
                                            "lookup-btn-spin",
                                            px(11.),
                                            p.accent,
                                        ))
                                    })
                                    .when(!is_loading_live, |el| {
                                        el.child(
                                            Icon::new(IconName::RefreshCw)
                                                .size(px(11.))
                                                .text_color(p.accent),
                                        )
                                    })
                                    .child(if last_explain.is_some() {
                                        "重新核对线上 ↵"
                                    } else {
                                        "查线上规则 ↵"
                                    }),
                            )
                        }),
                )
                // Middle strip: Live Surge Resolution Pipeline (shows ChinaMax.list + subrule!)
                .when(!self.new_rule_type.is_app(), |el| {
                    let pipe = if let Some(exp) = last_explain {
                        let pg_color = p.group_color(&exp.policy_group);
                        let show_final = !exp.final_node.is_empty()
                            && exp.final_node != exp.policy_group
                            && exp.final_node != format!("{} ({})", exp.policy_group, exp.policy_group);
                        h_flex()
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded_lg()
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .justify_between()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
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
                                            .child("Surge 实时命中"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(if exp.is_ruleset_match() {
                                                p.success.opacity(0.12)
                                            } else if exp.is_final_fallback() {
                                                p.warning.opacity(0.14)
                                            } else {
                                                p.accent_soft
                                            })
                                            .text_color(if exp.is_ruleset_match() {
                                                p.success
                                            } else if exp.is_final_fallback() {
                                                p.warning
                                            } else {
                                                p.accent
                                            })
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(exp.display_rule()),
                                    )
                                    .when(!exp.matched_subrule.is_empty(), |el| {
                                        el.child(
                                            Icon::new(IconName::ArrowRight)
                                                .size(px(11.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .bg(p.teal.opacity(0.12))
                                                .text_color(p.teal)
                                                .child(exp.matched_subrule.clone()),
                                        )
                                    })
                                    .when(!exp.policy_group.is_empty(), |el| {
                                        el.child(
                                            Icon::new(IconName::ArrowRight)
                                                .size(px(11.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(
                                            h_flex()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .bg(pg_color.opacity(0.14))
                                                .items_center()
                                                .gap_1()
                                                .child(color_dot(pg_color, px(6.)))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(pg_color)
                                                        .child(exp.policy_group.clone()),
                                                ),
                                        )
                                    })
                                    .when(show_final, |el| {
                                        el.child(
                                            Icon::new(IconName::ArrowRight)
                                                .size(px(11.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .bg(p.surface_subtle)
                                                .border_1()
                                                .border_color(p.border)
                                                .text_color(p.fg)
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(exp.final_node.clone()),
                                        )
                                    }),
                            )
                            .child(
                                div().text_xs().text_color(p.fg_muted).child(
                                    if exp.rule_source.is_empty() {
                                        exp.duration.clone()
                                    } else if exp.duration.is_empty() {
                                        exp.rule_source.clone()
                                    } else {
                                        format!("{} · {}", exp.rule_source, exp.duration)
                                    },
                                ),
                            )
                    } else if is_loading_live {
                        h_flex()
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded_lg()
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .items_center()
                            .gap_2()
                            .child(spinning_icon("pipe-spin", px(13.), p.accent))
                            .child(div().text_xs().text_color(p.fg_muted).child(format!(
                                "正在向 Surge 查询 {clean_query} 的真实命中规则（含外部规则集）…"
                            )))
                    } else {
                        h_flex()
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded_lg()
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Info)
                                    .size(px(13.))
                                    .text_color(p.fg_muted),
                            )
                            .child(div().text_xs().text_color(p.fg_muted).child(
                                if self.surge_cli_ready {
                                    "按回车或点右上角「查线上规则」查看 Surge 真实命中的规则集与节点"
                                } else {
                                    "当前处于离线模式，仅检索本地个人规则"
                                },
                            ))
                    };
                    el.child(pipe)
                })
                // Bottom action area: unmistakable guidance + policy pills + detailed composer shortcut
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .flex_wrap()
                                .gap_2()
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(p.fg_secondary).child(
                                    if has_local {
                                        "快捷切换策略组（点击立即生效）："
                                    } else if last_explain.is_some_and(|e| e.is_ruleset_match()) {
                                        "如需覆盖规则集默认分流，点下方策略组直接新增个人专属规则："
                                    } else {
                                        "点下方目标策略组一键新增规则，或打开详细配置设置参数/备注："
                                    },
                                ))
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .when_some(matched_rule_edit_id, |el, rid| {
                                            el.child(
                                                h_flex()
                                                    .id("lookup-edit-existing")
                                                    .px_2p5()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(p.border_strong)
                                                    .bg(p.surface)
                                                    .items_center()
                                                    .gap_1()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.bg(p.surface_hover).border_color(p.accent)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            if let Some(rule) = this
                                                                .workspace
                                                                .rules
                                                                .iter()
                                                                .find(|r| r.id == rid)
                                                                .cloned()
                                                            {
                                                                this.open_rule_editor(
                                                                    &rule, window, cx,
                                                                );
                                                            }
                                                        },
                                                    ))
                                                    .child(
                                                        Icon::new(IconName::Settings2)
                                                            .size(px(12.))
                                                            .text_color(p.accent),
                                                    )
                                                    .child("编辑此规则参数"),
                                            )
                                        })
                                        .when(!has_local, |el| {
                                            el.child(
                                                h_flex()
                                                    .id("lookup-open-composer")
                                                    .px_2p5()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .bg(p.accent_soft)
                                                    .border_1()
                                                    .border_color(p.accent.opacity(0.3))
                                                    .items_center()
                                                    .gap_1()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.accent)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.bg(p.accent.opacity(0.18))
                                                            .border_color(p.accent)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.open_composer_with(
                                                                query_for_composer.clone(),
                                                                rt_for_composer,
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(
                                                        Icon::new(IconName::Settings2)
                                                            .size(px(12.))
                                                            .text_color(p.accent),
                                                    )
                                                    .child("详细配置并新增…"),
                                            )
                                        }),
                                ),
                        )
                        .child(h_flex().flex_wrap().gap_1p5().children(group_pills)),
                ),
        )
    }

    // -------------------------------------------------------------------------
    // Installed macOS App Picker (Shared cleanly by Composer and Search)
    // -------------------------------------------------------------------------
    fn render_app_picker(
        &self,
        filter_raw: &str,
        for_composer: bool,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let q = filter_raw.trim().to_lowercase();
        let apps: Vec<(usize, &InstalledApp)> = self
            .installed_apps
            .iter()
            .enumerate()
            .filter(|(_, app)| {
                q.is_empty()
                    || app.name.to_lowercase().contains(&q)
                    || app.executable.to_lowercase().contains(&q)
                    || app.bundle_path.to_lowercase().contains(&q)
                    || app.bundle_id.to_lowercase().contains(&q)
            })
            .collect();
        let id_prefix = if for_composer { "comp-app" } else { "srch-app" };
        let rows: Vec<AnyElement> = apps
            .iter()
            .map(|(idx, app)| {
                let app = *app;
                let path_value = app.bundle_path.clone();
                let exe_value = app.executable.clone();
                let target_is_composer = for_composer;
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .gap_3()
                    .items_center()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(p.border)
                    .hover(move |s| s.bg(p.surface_hover))
                    .child(
                        div()
                            .w(px(28.))
                            .h(px(28.))
                            .rounded_lg()
                            .bg(p.violet.opacity(0.12))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(Icon::new(IconName::Cpu).size(px(14.)).text_color(p.violet)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(app.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(p.surface_subtle)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_color(p.fg_secondary)
                                            .flex_shrink_0()
                                            .child(format!("进程名 {}", app.executable)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .truncate()
                                    .child(app.bundle_path.clone()),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("{id_prefix}-path-{idx}")))
                                    .text_xs()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.violet.opacity(0.45))
                                    .bg(p.violet.opacity(0.10))
                                    .text_color(p.violet)
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(p.violet.opacity(0.18)).border_color(p.violet)
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if target_is_composer {
                                            this.composer_value_input.update(cx, |input, cx| {
                                                input.set_value(path_value.clone(), window, cx)
                                            });
                                            this.composer_type = RuleType::ProcessName;
                                            this.composer_error = None;
                                        } else {
                                            this.search_input.update(cx, |input, cx| {
                                                input.set_value(path_value.clone(), window, cx)
                                            });
                                            this.new_rule_type = RuleType::ProcessName;
                                            this.editing_rule_id = None;
                                        }
                                        cx.notify();
                                    }))
                                    .child("用 App 路径"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("{id_prefix}-exe-{idx}")))
                                    .text_xs()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface)
                                    .text_color(p.fg_secondary)
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(p.surface_hover)
                                            .text_color(p.fg)
                                            .border_color(p.accent)
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if target_is_composer {
                                            this.composer_value_input.update(cx, |input, cx| {
                                                input.set_value(exe_value.clone(), window, cx)
                                            });
                                            this.composer_type = RuleType::ProcessName;
                                            this.composer_error = None;
                                        } else {
                                            this.search_input.update(cx, |input, cx| {
                                                input.set_value(exe_value.clone(), window, cx)
                                            });
                                            this.new_rule_type = RuleType::ProcessName;
                                            this.editing_rule_id = None;
                                        }
                                        cx.notify();
                                    }))
                                    .child("仅进程名"),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        animated_panel(
            SharedString::from(format!("{id_prefix}-picker-panel")),
            v_flex()
                .w_full()
                .flex_shrink_0()
                .gap_2p5()
                .p_3()
                .rounded_xl()
                .bg(p.surface_subtle)
                .border_1()
                .border_color(p.border)
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap_3()
                        .child(
                            v_flex()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Icon::new(IconName::Cpu)
                                                .size(px(14.))
                                                .text_color(p.violet),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child("本机已安装 App"),
                                        ),
                                )
                                .child(div().text_xs().text_color(p.fg_muted).child(
                                    if for_composer {
                                        "点选「用 App 路径」自动填入上方（推荐，覆盖 App 内 Helper 进程），再选下方策略组"
                                    } else {
                                        "显示名可能与进程名不同 · 点选后自动填入，再点上方策略组新增"
                                    },
                                )),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .flex_shrink_0()
                                .when(self.apps_scanning, |el| {
                                    el.child(spinning_icon("app-scan-spin", px(13.), p.violet))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.fg_muted)
                                                .child("正在扫描…"),
                                        )
                                })
                                .when(self.apps_loaded && !self.apps_scanning, |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_color(p.fg_muted)
                                            .child(format!("{} 个 App", self.installed_apps.len())),
                                    )
                                })
                                .child(
                                    h_flex()
                                        .id(SharedString::from(format!("{id_prefix}-rescan")))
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
                                            this.rescan_apps(cx)
                                        }))
                                        .child(
                                            Icon::new(IconName::RefreshCw)
                                                .size(px(11.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child("重新扫描"),
                                ),
                        ),
                )
                .when(
                    self.apps_loaded && !self.installed_apps.is_empty() && apps.is_empty(),
                    |el| {
                        el.child(
                            div()
                                .px_3()
                                .py_4()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .child("没有匹配的本机 App"),
                        )
                    },
                )
                .when(self.apps_loaded && self.installed_apps.is_empty(), |el| {
                    el.child(
                        div()
                            .px_3()
                            .py_4()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child("未在 /Applications、/System/Applications 或 ~/Applications 发现 App"),
                    )
                })
                .when(self.apps_scanning && !self.apps_loaded, |el| {
                    el.child(
                        h_flex()
                            .px_3()
                            .py_4()
                            .items_center()
                            .gap_2()
                            .child(spinning_icon("app-list-spin", px(13.), p.violet))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .child("正在扫描 /Applications 与 /System/Applications …"),
                            ),
                    )
                })
                .when(!rows.is_empty(), |el| {
                    el.child(
                        v_flex()
                            .id(SharedString::from(format!("{id_prefix}-picker-list")))
                            .w_full()
                            .max_h(px(230.))
                            .overflow_y_scrollbar()
                            .rounded_lg()
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .children(rows),
                    )
                }),
        )
    }

    // -------------------------------------------------------------------------
    // Polished Rule Row with Spring Toggle Switch & Animated Inline Panels
    // -------------------------------------------------------------------------
    fn render_rule_row(
        &self,
        rule: &OverrideRule,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let rid = rule.id;
        let is_editing = self.editing_rule_id == Some(rid);
        let is_full_edit = self.rule_edit_id == Some(rid);
        let is_highlighted = self
            .highlighted_rule_value
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case(&rule.value));
        let current_group_label = self.workspace.group_label(&rule.group);
        let gcol = p.group_color(&rule.group);
        let rcol = p.rule_type_color(rule.rule_type);

        let other_flags = rule
            .extra_flags
            .split(',')
            .map(str::trim)
            .filter(|part| {
                !part.is_empty()
                    && !part.eq_ignore_ascii_case("extended-matching")
                    && !part.eq_ignore_ascii_case("include-children")
            })
            .collect::<Vec<_>>()
            .join(",");

        let picker = if is_editing {
            let group_buttons: Vec<_> = self
                .workspace
                .groups
                .iter()
                .map(|g| {
                    let active = rule.group == g.id;
                    let gid = g.id.clone();
                    let col = p.group_color(&g.id);
                    h_flex()
                        .id(SharedString::from(format!("pick-{rid}-{}", g.id)))
                        .px_2p5()
                        .py_1p5()
                        .rounded_lg()
                        .border_1()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .cursor_pointer()
                        .when(active, |el| {
                            el.bg(col)
                                .border_color(col)
                                .text_color(p.accent_fg)
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(!active, |el| {
                            el.bg(p.surface)
                                .border_color(p.border_strong)
                                .text_color(p.fg)
                                .hover(move |s| {
                                    s.bg(col.opacity(0.12)).border_color(col).text_color(col)
                                })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.move_rule(rid, gid.clone(), cx);
                        }))
                        .when(!active, |el| el.child(color_dot(col, px(6.))))
                        .child(g.label.clone())
                        .when(active, |el| {
                            el.child(
                                Icon::new(IconName::Check)
                                    .size(px(11.))
                                    .text_color(p.accent_fg),
                            )
                        })
                })
                .collect();

            Some(animated_panel(
                SharedString::from(format!("picker-{rid}-{}", self.picker_seq)),
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .bg(p.surface_subtle)
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child("切换至目标策略组："),
                    )
                    .child(h_flex().flex_wrap().gap_1p5().children(group_buttons)),
            ))
        } else {
            None
        };

        let editor = if is_full_edit {
            let type_buttons: Vec<_> = [
                RuleType::DomainSuffix,
                RuleType::Domain,
                RuleType::DomainKeyword,
                RuleType::ProcessName,
            ]
            .into_iter()
            .map(|rt| {
                let active = self.edit_type == rt;
                let tc = p.rule_type_color(rt);
                div()
                    .id(SharedString::from(format!(
                        "edit-type-{rid}-{}",
                        rt.as_surge_keyword()
                    )))
                    .px_2p5()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .text_xs()
                    .cursor_pointer()
                    .border_color(if active { tc } else { p.border_strong })
                    .bg(if active { tc.opacity(0.12) } else { p.surface })
                    .text_color(if active { tc } else { p.fg })
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .hover(move |s| s.border_color(tc))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_type = rt;
                        if rt.is_app() {
                            this.edit_flags =
                                set_rule_flag(&this.edit_flags, "extended-matching", false);
                            this.ensure_apps_scanned(cx);
                        } else {
                            this.edit_flags =
                                set_rule_flag(&this.edit_flags, "include-children", false);
                        }
                        this.edit_error = None;
                        cx.notify();
                    }))
                    .child(rt.short_label())
            })
            .collect();

            let mut group_options: Vec<(String, String)> = self
                .workspace
                .groups
                .iter()
                .map(|g| (g.id.clone(), g.label.clone()))
                .collect();
            if !self.edit_group.is_empty()
                && !group_options.iter().any(|(id, _)| id == &self.edit_group)
            {
                group_options.push((
                    self.edit_group.clone(),
                    self.workspace.group_label(&self.edit_group),
                ));
            }
            let group_buttons: Vec<_> = group_options
                .into_iter()
                .map(|(gid, label)| {
                    let active = self.edit_group == gid;
                    let gid_click = gid.clone();
                    let col = p.group_color(&gid);
                    h_flex()
                        .id(SharedString::from(format!("edit-grp-{rid}-{gid}")))
                        .px_2p5()
                        .py_1()
                        .rounded_lg()
                        .border_1()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .cursor_pointer()
                        .when(active, |el| {
                            el.bg(col)
                                .border_color(col)
                                .text_color(p.accent_fg)
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(!active, |el| {
                            el.bg(p.surface)
                                .border_color(p.border_strong)
                                .text_color(p.fg)
                                .hover(move |s| {
                                    s.bg(col.opacity(0.12)).border_color(col).text_color(col)
                                })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_group = gid_click.clone();
                            cx.notify();
                        }))
                        .when(!active, |el| el.child(color_dot(col, px(6.))))
                        .child(label)
                })
                .collect();

            let flag_name = if self.edit_type.is_app() {
                "include-children"
            } else {
                "extended-matching"
            };
            let flag_active = rule_has_flag(&self.edit_flags, flag_name);
            let flag_hint = if self.edit_type.is_app() {
                "同时匹配 App 启动的子进程"
            } else {
                "按 TLS SNI / HTTP Host 兜底匹配，避免只连 IP 时漏掉"
            };

            Some(animated_panel(
                SharedString::from(format!("editor-{rid}-{}", self.editor_seq)),
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_4()
                    .py_3p5()
                    .gap_2p5()
                    .bg(p.surface_subtle)
                    .border_t_1()
                    .border_color(p.accent.opacity(0.25))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                div()
                                    .w(px(58.))
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_muted)
                                    .child("规则类型"),
                            )
                            .children(type_buttons),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(58.))
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_muted)
                                    .child("匹配值"),
                            )
                            .child(
                                h_flex()
                                    .flex_1()
                                    .h(px(34.))
                                    .items_center()
                                    .px_2()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface)
                                    .child(div().flex_1().child(
                                        Input::new(&self.edit_value_input).appearance(false),
                                    )),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .flex_wrap()
                            .child(
                                div()
                                    .w(px(58.))
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_muted)
                                    .child("策略组"),
                            )
                            .children(group_buttons),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                div()
                                    .w(px(58.))
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_muted)
                                    .child("参数"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("edit-flag-{rid}")))
                                    .px_2p5()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if flag_active {
                                        p.accent
                                    } else {
                                        p.border_strong
                                    })
                                    .bg(if flag_active {
                                        p.accent_soft
                                    } else {
                                        p.surface
                                    })
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if flag_active { p.accent } else { p.fg })
                                    .cursor_pointer()
                                    .hover(move |s| s.border_color(p.accent))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let next = !rule_has_flag(&this.edit_flags, flag_name);
                                        this.edit_flags =
                                            set_rule_flag(&this.edit_flags, flag_name, next);
                                        cx.notify();
                                    }))
                                    .child(if flag_active {
                                        format!("✓ {flag_name}")
                                    } else {
                                        format!("＋ {flag_name}")
                                    }),
                            )
                            .child(div().text_xs().text_color(p.fg_muted).child(flag_hint)),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(58.))
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_muted)
                                    .child("备注"),
                            )
                            .child(
                                h_flex()
                                    .flex_1()
                                    .h(px(34.))
                                    .items_center()
                                    .px_2()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface)
                                    .child(div().flex_1().child(
                                        Input::new(&self.edit_note_input).appearance(false),
                                    )),
                            ),
                    )
                    .when_some(self.edit_error.clone(), |el, err| {
                        el.child(div().text_xs().text_color(p.danger).child(err))
                    })
                    .child(
                        h_flex()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id(SharedString::from(format!("edit-cancel-{rid}")))
                                    .px_3()
                                    .py_1p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface)
                                    .text_xs()
                                    .text_color(p.fg_secondary)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.rule_edit_id = None;
                                        this.edit_error = None;
                                        cx.notify();
                                    }))
                                    .child("取消"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("edit-save-{rid}")))
                                    .px_3p5()
                                    .py_1p5()
                                    .rounded_lg()
                                    .bg(p.primary_gradient())
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.accent_fg)
                                    .shadow(p.accent_shadows())
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.primary_gradient_hover()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_rule_edit(cx);
                                    }))
                                    .child("保存并应用"),
                            ),
                    ),
            ))
        } else {
            None
        };

        v_flex()
            .w_full()
            .flex_shrink_0()
            .border_b_1()
            .border_color(p.border)
            .when(is_highlighted, |el| el.bg(p.accent_soft.opacity(0.65)))
            .when(!rule.enabled, |el| el.opacity(0.5))
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .hover(move |s| s.bg(p.surface_hover))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_3()
                            .min_w_0()
                            .flex_1()
                            // Tactile Spring Toggle Switch!
                            .child(
                                spring_toggle_switch(
                                    SharedString::from(format!("toggle-{rid}")),
                                    rule.enabled,
                                    p.success,
                                    p,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.toggle_rule(rid, cx);
                                    },
                                )),
                            )
                            // Rule type badge with subtle semantic tint
                            .child(
                                h_flex()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(rcol.opacity(0.11))
                                    .border_1()
                                    .border_color(rcol.opacity(0.22))
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .when(rule.rule_type.is_app(), |el| {
                                        el.child(
                                            Icon::new(IconName::Cpu).size(px(11.)).text_color(rcol),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rcol)
                                            .child(rule.rule_type.badge_label()),
                                    ),
                            )
                            // Value + Note + Interactive Flags
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .flex_1()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(rule.value.clone()),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .flex_wrap()
                                            .when(!rule.note.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(p.fg_muted)
                                                        .truncate()
                                                        .child(rule.note.clone()),
                                                )
                                            })
                                            .when(!rule.rule_type.is_app(), |el| {
                                                let active = rule_has_flag(
                                                    &rule.extra_flags,
                                                    "extended-matching",
                                                );
                                                el.child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "flag-ext-{rid}"
                                                        )))
                                                        .text_xs()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .border_1()
                                                        .border_color(if active {
                                                            p.accent.opacity(0.4)
                                                        } else {
                                                            p.border
                                                        })
                                                        .bg(if active {
                                                            p.accent_soft
                                                        } else {
                                                            p.surface_subtle
                                                        })
                                                        .text_color(if active {
                                                            p.accent
                                                        } else {
                                                            p.fg_muted
                                                        })
                                                        .cursor_pointer()
                                                        .hover(move |s| {
                                                            s.border_color(p.accent)
                                                                .text_color(p.accent)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.toggle_rule_flag(
                                                                    rid,
                                                                    "extended-matching",
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(if active {
                                                            "extended-matching ✓"
                                                        } else {
                                                            "＋ extended-matching"
                                                        }),
                                                )
                                            })
                                            .when(rule.rule_type.is_app(), |el| {
                                                let active = rule_has_flag(
                                                    &rule.extra_flags,
                                                    "include-children",
                                                );
                                                el.child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "flag-children-{rid}"
                                                        )))
                                                        .text_xs()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .border_1()
                                                        .border_color(if active {
                                                            p.violet.opacity(0.45)
                                                        } else {
                                                            p.border
                                                        })
                                                        .bg(if active {
                                                            p.violet.opacity(0.12)
                                                        } else {
                                                            p.surface_subtle
                                                        })
                                                        .text_color(if active {
                                                            p.violet
                                                        } else {
                                                            p.fg_muted
                                                        })
                                                        .cursor_pointer()
                                                        .hover(move |s| {
                                                            s.border_color(p.violet)
                                                                .text_color(p.violet)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.toggle_rule_flag(
                                                                    rid,
                                                                    "include-children",
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(if active {
                                                            "include-children ✓"
                                                        } else {
                                                            "＋ include-children"
                                                        }),
                                                )
                                            })
                                            .when(!other_flags.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .bg(p.surface_subtle)
                                                        .text_color(p.fg_muted)
                                                        .child(other_flags.clone()),
                                                )
                                            }),
                                    ),
                            ),
                    )
                    // Right controls: Semantic group pill + Edit + Delete
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(
                                h_flex()
                                    .id(SharedString::from(format!("edit-grp-{rid}")))
                                    .px_2p5()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if is_editing {
                                        gcol
                                    } else {
                                        gcol.opacity(0.28)
                                    })
                                    .bg(if is_editing {
                                        gcol.opacity(0.16)
                                    } else {
                                        gcol.opacity(0.09)
                                    })
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(gcol)
                                    .cursor_pointer()
                                    .hover(move |s| s.border_color(gcol).bg(gcol.opacity(0.18)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.rule_edit_id = None;
                                        this.editing_rule_id = if this.editing_rule_id == Some(rid)
                                        {
                                            None
                                        } else {
                                            this.picker_seq = this.picker_seq.wrapping_add(1);
                                            Some(rid)
                                        };
                                        cx.notify();
                                    }))
                                    .child(color_dot(gcol, px(6.)))
                                    .child(current_group_label)
                                    .child(spring_chevron(
                                        SharedString::from(format!("chev-grp-{rid}")),
                                        is_editing,
                                        px(12.),
                                        gcol,
                                    )),
                            )
                            .child(
                                h_flex()
                                    .id(SharedString::from(format!("edit-rule-{rid}")))
                                    .px_2p5()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if is_full_edit { p.accent } else { p.border })
                                    .bg(if is_full_edit {
                                        p.accent_soft
                                    } else {
                                        p.surface
                                    })
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if is_full_edit {
                                        p.accent
                                    } else {
                                        p.fg_secondary
                                    })
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.border_color(p.accent)
                                            .bg(p.surface_hover)
                                            .text_color(p.fg)
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if this.rule_edit_id == Some(rid) {
                                            this.rule_edit_id = None;
                                            cx.notify();
                                        } else if let Some(rule) = this
                                            .workspace
                                            .rules
                                            .iter()
                                            .find(|r| r.id == rid)
                                            .cloned()
                                        {
                                            this.open_rule_editor(&rule, window, cx);
                                        }
                                    }))
                                    .child(Icon::new(IconName::Settings2).size(px(12.)).text_color(
                                        if is_full_edit { p.accent } else { p.fg_muted },
                                    ))
                                    .child("编辑"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("del-{rid}")))
                                    .w(px(28.))
                                    .h(px(28.))
                                    .rounded_lg()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(p.fg_muted)
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(p.danger.opacity(0.12)).text_color(p.danger)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_rule(rid, cx);
                                    }))
                                    .child(Icon::new(IconName::Close).size(px(13.))),
                            ),
                    ),
            )
            .children(picker)
            .children(editor)
    }
}
