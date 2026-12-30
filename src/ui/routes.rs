use super::style::{
    Palette, animated_inspector_content, animated_panel, color_dot, policy_badge, rule_type_tag,
    spinning_icon, spring_toggle_switch,
};
use super::*;
use crate::apps::InstalledApp;

mod app_picker;
mod inspector;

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
            RuleType::ProcessName => {
                if crate::surge::is_mihomo_backend() || cfg!(target_os = "windows") {
                    "Cursor.exe".to_string()
                } else {
                    "/Applications/App.app/".to_string()
                }
            }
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
        let mono = cx.theme().mono_font_family.clone();

        let raw_query = self.routes.search_input.read(cx).value().trim().to_string();
        let clean_query = normalize_input(&raw_query, self.routes.new_rule_type);
        let current_override = self
            .workspace
            .find_active_override(&clean_query, self.routes.new_rule_type)
            .cloned();

        // Count rules per category for underline tab bar (Design 2)
        let total_cnt = self.workspace.rules.len();
        let suffix_cnt = self
            .workspace
            .rules
            .iter()
            .filter(|r| r.rule_type == RuleType::DomainSuffix)
            .count();
        let domain_cnt = self
            .workspace
            .rules
            .iter()
            .filter(|r| r.rule_type == RuleType::Domain)
            .count();
        let keyword_cnt = self
            .workspace
            .rules
            .iter()
            .filter(|r| r.rule_type == RuleType::DomainKeyword)
            .count();
        let app_cnt = self
            .workspace
            .rules
            .iter()
            .filter(|r| r.rule_type == RuleType::ProcessName)
            .count();

        let tab_specs = [
            (RuleKindFilter::All, "tab-all", "全部规则", total_cnt),
            (
                RuleKindFilter::DomainSuffix,
                "tab-suffix",
                "域名后缀",
                suffix_cnt,
            ),
            (RuleKindFilter::Domain, "tab-domain", "精确域名", domain_cnt),
            (
                RuleKindFilter::DomainKeyword,
                "tab-keyword",
                "关键词",
                keyword_cnt,
            ),
            (RuleKindFilter::ProcessName, "tab-app", "App 进程", app_cnt),
        ];

        let category_tabs: Vec<_> = tab_specs
            .into_iter()
            .map(|(kf, id_str, label, cnt)| {
                let active = self.routes.kind_filter == kf;
                h_flex()
                    .id(id_str)
                    .test_support()
                    .h_full()
                    .px_2p5()
                    .items_center()
                    .gap_1p5()
                    .relative()
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { p.fg } else { p.fg_muted })
                    .hover(move |s| s.text_color(p.fg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.routes.kind_filter = kf;
                        cx.notify();
                    }))
                    .child(label)
                    .child(
                        div()
                            .text_size(px(10.5))
                            .px_1p5()
                            .py(px(0.5))
                            .rounded_full()
                            .font_weight(FontWeight::MEDIUM)
                            .bg(if active {
                                if p.is_dark { p.accent } else { p.accent_soft }
                            } else {
                                p.surface_subtle
                            })
                            .text_color(if active {
                                if p.is_dark { p.accent_fg } else { p.accent }
                            } else {
                                p.fg_muted
                            })
                            .child(cnt.to_string()),
                    )
                    .when(active, |el| {
                        el.child(
                            div()
                                .h(px(2.))
                                .rounded_full()
                                .bg(p.accent)
                                .absolute()
                                .bottom_0()
                                .left_2()
                                .right_2(),
                        )
                    })
            })
            .collect();

        // Compact single-strip Policy Group Filter Pills
        let mut group_counts: Vec<(&PolicyGroup, usize)> = self
            .workspace
            .groups
            .iter()
            .map(|g| {
                let cnt = self
                    .workspace
                    .rules
                    .iter()
                    .filter(|r| r.group == g.id)
                    .count();
                (g, cnt)
            })
            .filter(|(g, cnt)| {
                *cnt > 0
                    || self.routes.filter_group_id.as_deref() == Some(g.id.as_str())
                    || g.id == "DIRECT"
                    || g.id == "REJECT"
            })
            .collect();
        group_counts.sort_by(|a, b| b.1.cmp(&a.1));

        let mut group_filter_pills: Vec<AnyElement> = Vec::new();
        let all_grp = self.routes.filter_group_id.is_none();
        group_filter_pills.push(
            div()
                .id("rf-all")
                .test_support()
                .px_2p5()
                .py(px(3.))
                .rounded_full()
                .border_1()
                .text_size(px(11.5))
                .cursor_pointer()
                .when(all_grp, |el| {
                    el.bg(p.fg)
                        .border_color(p.fg)
                        .text_color(p.surface)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!all_grp, |el| {
                    el.bg(p.surface)
                        .border_color(p.border)
                        .text_color(p.fg_secondary)
                        .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.routes.filter_group_id = None;
                    cx.notify();
                }))
                .child("全部策略")
                .into_any_element(),
        );

        for (idx, (g, cnt)) in group_counts.iter().enumerate() {
            let sel = self.routes.filter_group_id.as_deref() == Some(g.id.as_str());
            let gid = g.id.clone();
            let gcol = p.group_color(&g.id);
            group_filter_pills.push(
                h_flex()
                    .id(SharedString::from(format!("rf-grp-{idx}")))
                    .test_support()
                    .px_2()
                    .py(px(3.))
                    .rounded_full()
                    .border_1()
                    .items_center()
                    .gap_1()
                    .text_size(px(11.5))
                    .cursor_pointer()
                    .when(sel, |el| {
                        el.bg(gcol.opacity(if p.is_dark { 0.22 } else { 0.13 }))
                            .border_color(gcol)
                            .text_color(gcol)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!sel, |el| {
                        el.bg(p.surface)
                            .border_color(p.border)
                            .text_color(p.fg_secondary)
                            .hover(move |s| {
                                s.bg(p.surface_hover)
                                    .text_color(p.fg)
                                    .border_color(gcol.opacity(0.6))
                            })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.routes.filter_group_id =
                            if this.routes.filter_group_id.as_deref() == Some(gid.as_str()) {
                                None
                            } else {
                                Some(gid.clone())
                            };
                        cx.notify();
                    }))
                    .child(color_dot(gcol, px(5.5)))
                    .child(format!("{} ({cnt})", g.label))
                    .into_any_element(),
            );
        }

        let total_personal_hits = self.routes.cached_total_personal_hits;
        let active_rules_total = self.workspace.rules.iter().filter(|r| r.enabled).count();

        let dist_segments: Vec<AnyElement> = if total_cnt > 0 {
            group_counts
                .iter()
                .enumerate()
                .filter(|(_, (_, cnt))| *cnt > 0)
                .map(|(idx, (g, cnt))| {
                    let frac = (*cnt as f32 / total_cnt as f32).max(0.02);
                    let gcol = p.group_color(&g.id);
                    let gid = g.id.clone();
                    let dimmed = self
                        .routes.filter_group_id
                        .as_deref()
                        .is_some_and(|sel| sel != g.id.as_str());
                    div()
                        .id(SharedString::from(format!("rf-dist-{idx}")))
                        .h_full()
                        .w(relative(frac))
                        .bg(if dimmed {
                            gcol.opacity(0.24)
                        } else {
                            gcol.opacity(0.88)
                        })
                        .cursor_pointer()
                        .hover(move |s| s.bg(gcol))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.routes.filter_group_id =
                                if this.routes.filter_group_id.as_deref() == Some(gid.as_str()) {
                                    None
                                } else {
                                    Some(gid.clone())
                                };
                            cx.notify();
                        }))
                        .into_any_element()
                })
                .collect()
        } else {
            Vec::new()
        };

        // Filter rules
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
                if self.routes.only_enabled_filter && !r.enabled {
                    return false;
                }
                if let Some(ref gid) = self.routes.filter_group_id {
                    if r.group != *gid {
                        return false;
                    }
                }
                match self.routes.kind_filter {
                    RuleKindFilter::All => {}
                    RuleKindFilter::DomainSuffix if r.rule_type != RuleType::DomainSuffix => {
                        return false;
                    }
                    RuleKindFilter::Domain if r.rule_type != RuleType::Domain => return false,
                    RuleKindFilter::DomainKeyword if r.rule_type != RuleType::DomainKeyword => {
                        return false;
                    }
                    RuleKindFilter::ProcessName if r.rule_type != RuleType::ProcessName => {
                        return false;
                    }
                    _ => {}
                }
                if !q_lower.is_empty() {
                    let hay = format!(
                        "{} {} {} {}",
                        r.value,
                        r.group,
                        r.note,
                        r.rule_type.as_surge_keyword()
                    )
                    .to_lowercase();
                    if !hay.contains(&q_lower)
                        && current_override.as_ref().map(|x| x.id) != Some(r.id)
                    {
                        return false;
                    }
                }
                true
            })
            .collect();

        let has_filters = self.routes.filter_group_id.is_some()
            || self.routes.kind_filter != RuleKindFilter::All
            || self.routes.only_enabled_filter;

        // On-demand Service Bundles strip
        let bundles_bar = if self.routes.bundles_open {
            Some(self.render_bundles_bar(p, cx).into_any_element())
        } else {
            None
        };

        // On-demand Live Surge Lookup Banner (when user typed into top search bar)
        let lookup_banner = if !clean_query.is_empty() {
            Some(
                self.render_lookup_banner(&clean_query, current_override.as_ref(), p, cx)
                    .into_any_element(),
            )
        } else {
            None
        };

        let rules_body: Vec<AnyElement> =
            if filtered_rules.is_empty() {
                let prefill_val = if !clean_query.is_empty() {
                    clean_query.clone()
                } else {
                    raw_query.clone()
                };
                let prefill_rt = self.routes.new_rule_type;
                vec![
                    v_flex()
                        .w_full()
                        .py_12()
                        .px_6()
                        .items_center()
                        .gap_2p5()
                        .child(
                            div()
                                .w(px(40.))
                                .h(px(40.))
                                .rounded_full()
                                .bg(p.surface_subtle)
                                .border_1()
                                .border_color(p.border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::Network)
                                        .size(px(18.))
                                        .text_color(p.fg_muted),
                                ),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.fg)
                                .child(if !raw_query.is_empty() {
                                    format!("个人规则中未找到「{raw_query}」")
                                } else {
                                    "当前筛选条件下暂无规则".to_string()
                                }),
                        )
                        .child(div().text_xs().text_color(p.fg_muted).child(
                            if !raw_query.is_empty() {
                                "上方已查询 Surge 线上实际命中去向；如需专属覆写，可一键新建规则"
                            } else {
                                "切换筛选条件，或按 ⌘N 创建新的分流规则"
                            },
                        ))
                        .child(
                            h_flex()
                                .pt_1()
                                .gap_2()
                                .when(!prefill_val.is_empty(), |el| {
                                    let pv = prefill_val.clone();
                                    el.child(
                                        h_flex()
                                            .id("empty-add-rule")
                                            .test_support()
                                            .px_3()
                                            .py_1p5()
                                            .rounded_lg()
                                            .bg(p.primary_bg())
                                            .text_color(p.accent_fg)
                                            .items_center()
                                            .gap_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .cursor_pointer()
                                            .shadow(p.accent_shadows())
                                            .hover(move |s| s.bg(p.primary_bg_hover()))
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
                                                    .size(px(12.5))
                                                    .text_color(p.accent_fg),
                                            )
                                            .child(format!("为「{prefill_val}」新建规则")),
                                    )
                                })
                                .when(has_filters, |el| {
                                    el.child(
                                        div()
                                            .id("empty-reset-filter")
                                            .test_support()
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
                                                this.routes.filter_group_id = None;
                                                this.routes.kind_filter = RuleKindFilter::All;
                                                this.routes.only_enabled_filter = false;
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
                    .map(|r| {
                        let is_dirty = self.routes.cached_dirty_ids.contains(&r.id);
                        self.render_rule_row(r, is_dirty, mono.clone(), p, cx)
                            .into_any_element()
                    })
                    .collect()
            };

        let inspector_drawer = if self.routes.inspector_mounted {
            let spring = SpringAnimation::new(SpringConfig::new(420.0, 34.0, 1.0))
                .to(if self.routes.inspector_open {
                    px(0.)
                } else {
                    px(-332.)
                })
                .from(if self.routes.inspector_slide_from_edge {
                    px(-332.)
                } else {
                    px(0.)
                })
                .with_epsilon(0.5);
            Some(
                div()
                    .id("right-inspector-shell")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(px(332.))
                    .overflow_hidden()
                    .border_l_1()
                    .border_color(p.border_strong)
                    .shadow(p.floating_shadows())
                    .when(self.routes.inspector_open, |el| {
                        el.occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                            .on_scroll(|_, _, cx| cx.stop_propagation())
                    })
                    .child(self.render_inspector(p, cx))
                    .with_spring("inspector-slide-spring", spring, |el, right| {
                        el.right(right)
                    })
                    .into_any_element(),
            )
        } else {
            None
        };

        v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            // Center Master Table Pane (never shifts or reflows — right drawer overlays cleanly on top)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .bg(p.surface)
                    // 1. Underline Category Tab Bar (Design 2)
                    .child(
                        h_flex()
                            .w_full()
                            .h(px(40.))
                            .flex_shrink_0()
                            .px_4()
                            .justify_between()
                            .items_center()
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                h_flex()
                                    .h_full()
                                    .items_center()
                                    .gap_1()
                                    .children(category_tabs),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .id("filter-only-enabled")
                                            .test_support()
                                            .px_2()
                                            .py(px(3.))
                                            .rounded_md()
                                            .border_1()
                                            .border_color(if self.routes.only_enabled_filter {
                                                p.accent
                                            } else {
                                                p.border
                                            })
                                            .bg(if self.routes.only_enabled_filter {
                                                p.accent_soft
                                            } else {
                                                p.surface_subtle
                                            })
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if self.routes.only_enabled_filter {
                                                p.accent
                                            } else {
                                                p.fg_muted
                                            })
                                            .cursor_pointer()
                                            .hover(move |s| s.text_color(p.fg))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.routes.only_enabled_filter =
                                                    !this.routes.only_enabled_filter;
                                                cx.notify();
                                            }))
                                            .child("仅看启用"),
                                    )
                                    .when(has_filters, |el| {
                                        el.child(
                                            div()
                                                .id("filter-reset-all")
                                                .test_support()
                                                .px_2()
                                                .py(px(3.))
                                                .rounded_md()
                                                .text_size(px(11.))
                                                .text_color(p.accent)
                                                .cursor_pointer()
                                                .hover(move |s| s.bg(p.accent_soft))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.routes.filter_group_id = None;
                                                    this.routes.kind_filter = RuleKindFilter::All;
                                                    this.routes.only_enabled_filter = false;
                                                    cx.notify();
                                                }))
                                                .child("清空筛选"),
                                        )
                                    }),
                            ),
                    )
                    // 2. Sleek Compact Policy Group Distribution Bar + Filter Strip
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_4()
                            .py_2()
                            .gap_2()
                            .bg(p.canvas)
                            .border_b_1()
                            .border_color(p.border)
                            .when(!dist_segments.is_empty(), |el| {
                                el.child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_3()
                                        .child(
                                            h_flex()
                                                .flex_1()
                                                .h(px(6.))
                                                .rounded_full()
                                                .bg(p.surface_subtle)
                                                .overflow_hidden()
                                                .gap(px(1.5))
                                                .children(dist_segments),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_2()
                                                .flex_shrink_0()
                                                .font_family(mono.clone())
                                                .text_size(px(10.5))
                                                .text_color(p.fg_muted)
                                                .child(format!(
                                                    "启用 {active_rules_total}/{total_cnt}"
                                                ))
                                                .when(total_personal_hits > 0, |h_el| {
                                                    h_el.child(
                                                        div()
                                                            .text_color(p.accent)
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .child(format!(
                                                                "命中 {total_personal_hits} 次"
                                                            )),
                                                    )
                                                }),
                                        ),
                                )
                            })
                            .child(
                                h_flex()
                                    .w_full()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .children(group_filter_pills),
                            ),
                    )
                    // 3. On-demand Bundles Strip & Live Surge Explain Banner
                    .children(bundles_bar)
                    .children(lookup_banner)
                    // 4. Structured Column Header (Designs 2 & 3)
                    .child(
                        h_flex()
                            .w_full()
                            .h(px(30.))
                            .flex_shrink_0()
                            .px_4()
                            .gap_3()
                            .items_center()
                            .bg(p.surface_subtle)
                            .border_b_1()
                            .border_color(p.border)
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg_muted)
                            .child(div().flex_1().min_w_0().child("规则 / 目标"))
                            .child(div().w(px(114.)).flex_shrink_0().child("匹配类型"))
                            .child(div().w(px(112.)).flex_shrink_0().child("策略组"))
                            .child(div().w(px(56.)).flex_shrink_0().text_right().child("命中"))
                            .child(div().w(px(42.)).flex_shrink_0().text_right().child("状态")),
                    )
                    // 5. Scrollable Rule Rows
                    .child(
                        div()
                            .id("routes-table-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(
                                v_flex()
                                    .w_full()
                                    .flex_shrink_0()
                                    .pb(px(88.))
                                    .children(rules_body),
                            ),
                    ),
            )
            // Right Collapsible Inspector with Smooth Zero-Reflow Slide Animation
            .children(inspector_drawer)
    }

    // -------------------------------------------------------------------------
    // High-Density Table Rule Row (Designs 1, 2 & 3 Fusion)
    // -------------------------------------------------------------------------
    fn render_rule_row(
        &self,
        rule: &OverrideRule,
        is_dirty: bool,
        mono: SharedString,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let rid = rule.id;
        let is_selected =
            self.routes.inspector_open && self.routes.inspector_mode == Some(InspectorMode::EditRule(rid));
        let is_group_picker_open = self.routes.editing_rule_id == Some(rid);
        let is_highlighted = self
            .routes.highlighted_rule_value
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case(&rule.value));
        let current_group_label = self.workspace.group_label(&rule.group);
        let gcol = p.group_color(&rule.group);
        let rcol = p.rule_type_color(rule.rule_type);

        let has_sni =
            !rule.rule_type.is_app() && rule_has_flag(&rule.extra_flags, "extended-matching");
        let has_children =
            rule.rule_type.is_app() && rule_has_flag(&rule.extra_flags, "include-children");

        let app_icon = self.routes.cached_rule_icons.get(&rid).cloned();
        let rule_hits = self.routes.cached_rule_hits.get(&rid).copied().unwrap_or(0);

        // Compact inline policy picker when clicking the policy pill directly
        let quick_picker = if is_group_picker_open {
            let buttons: Vec<_> = self
                .workspace
                .groups
                .iter()
                .map(|g| {
                    let active = rule.group == g.id;
                    let gid = g.id.clone();
                    let col = p.group_color(&g.id);
                    h_flex()
                        .id(SharedString::from(format!("pick-{rid}-{}", g.id)))
                        .test_support()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .items_center()
                        .gap_1()
                        .text_size(px(11.5))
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
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.move_rule(rid, gid.clone(), window, cx);
                        }))
                        .when(!active, |el| el.child(color_dot(col, px(5.5))))
                        .child(g.label.clone())
                })
                .collect();

            Some(animated_panel(
                SharedString::from(format!("picker-{rid}-{}", self.routes.picker_seq)),
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .gap_1p5()
                    .flex_wrap()
                    .items_center()
                    .bg(p.surface_subtle)
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_muted)
                            .pr_1()
                            .child("快速改组:"),
                    )
                    .children(buttons),
            ))
        } else {
            None
        };

        v_flex()
            .w_full()
            .flex_shrink_0()
            .border_b_1()
            .border_color(if is_selected {
                p.row_selected_border
            } else {
                p.border
            })
            .child(
                h_flex()
                    .id(SharedString::from(format!("rule-row-{rid}")))
                    .test_support()
                    .w_full()
                    .px_4()
                    .py(px(8.5))
                    .gap_3()
                    .items_center()
                    .relative()
                    .cursor_pointer()
                    .when(is_selected, |el| el.bg(p.row_selected))
                    .when(!is_selected && is_highlighted, |el| {
                        el.bg(p.accent_soft.opacity(0.65))
                    })
                    .when(!is_selected && !is_highlighted, |el| {
                        el.hover(move |s| s.bg(p.surface_hover))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_rule_for_inspector(rid, window, cx);
                    }))
                    // Left selection accent bar
                    .when(is_selected, |el| {
                        el.child(
                            div()
                                .w(px(3.))
                                .h_full()
                                .bg(p.accent)
                                .absolute()
                                .left_0()
                                .top_0(),
                        )
                    })
                    // Col 1: Semantic Icon + Pattern + Subtle Note/Flag
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
                            .when(!rule.enabled, |el| el.opacity(0.46))
                            .child(if let Some(icon) = app_icon {
                                div()
                                    .w(px(28.))
                                    .h(px(28.))
                                    .rounded_lg()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(img(icon).w(px(26.)).h(px(26.)).rounded(px(6.)))
                                    .into_any_element()
                            } else {
                                div()
                                    .w(px(28.))
                                    .h(px(28.))
                                    .rounded_lg()
                                    .bg(rcol.opacity(if p.is_dark { 0.15 } else { 0.10 }))
                                    .border_1()
                                    .border_color(rcol.opacity(if p.is_dark { 0.25 } else { 0.18 }))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(
                                        Icon::new(rule_type_icon(rule.rule_type))
                                            .size(px(13.5))
                                            .text_color(rcol),
                                    )
                                    .into_any_element()
                            })
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(1.5))
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_size(px(13.))
                                                    .font_weight(if is_selected {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::MEDIUM
                                                    })
                                                    .text_color(p.fg)
                                                    .truncate()
                                                    .child(rule.value.clone()),
                                            )
                                            .when(has_sni, |el| {
                                                el.child(
                                                    div()
                                                        .text_size(px(9.5))
                                                        .px_1()
                                                        .py(px(0.5))
                                                        .rounded(px(4.))
                                                        .bg(p.surface_subtle)
                                                        .border_1()
                                                        .border_color(p.border)
                                                        .text_color(p.fg_muted)
                                                        .flex_shrink_0()
                                                        .child("SNI"),
                                                )
                                            })
                                            .when(has_children, |el| {
                                                el.child(
                                                    div()
                                                        .text_size(px(9.5))
                                                        .px_1()
                                                        .py(px(0.5))
                                                        .rounded(px(4.))
                                                        .bg(p.violet.opacity(0.11))
                                                        .text_color(p.violet)
                                                        .flex_shrink_0()
                                                        .child("子进程"),
                                                )
                                            })
                                            .when(is_dirty, |el| {
                                                el.child(color_dot(p.warning, px(5.5)))
                                            }),
                                    )
                                    .when(!rule.note.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.fg_muted)
                                                .truncate()
                                                .child(rule.note.clone()),
                                        )
                                    }),
                            ),
                    )
                    // Col 2: Monospace Match Type Pill (Designs 2 & 3)
                    .child(
                        div()
                            .w(px(114.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .when(!rule.enabled, |el| el.opacity(0.5))
                            .child(rule_type_tag(rule.rule_type, mono.clone(), p)),
                    )
                    // Col 3: Dot-Prefixed Semantic Policy Badge (clickable for quick group switch)
                    .child(
                        div()
                            .w(px(112.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .when(!rule.enabled, |el| el.opacity(0.5))
                            .child(
                                div()
                                    .id(SharedString::from(format!("row-grp-{rid}")))
                                    .test_support()
                                    .max_w_full()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.routes.editing_rule_id = if this.routes.editing_rule_id == Some(rid)
                                        {
                                            None
                                        } else {
                                            this.routes.picker_seq = this.routes.picker_seq.wrapping_add(1);
                                            Some(rid)
                                        };
                                        cx.notify();
                                    }))
                                    .child(policy_badge(current_group_label, gcol, p)),
                            ),
                    )
                    // Col 4: Real Rule Match Hits (Designs 2 & 3)
                    .child(
                        div()
                            .w(px(56.))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .items_center()
                            .when(!rule.enabled, |el| el.opacity(0.5))
                            .child(if rule_hits > 0 {
                                let hot = rule_hits >= 10;
                                div()
                                    .text_size(px(11.))
                                    .font_family(mono)
                                    .font_weight(if hot {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(px(5.))
                                    .bg(if hot { p.accent_soft } else { p.surface_subtle })
                                    .text_color(if hot { p.accent } else { p.fg_secondary })
                                    .child(format!("{rule_hits} 次"))
                                    .into_any_element()
                            } else {
                                div()
                                    .text_size(px(11.))
                                    .font_family(mono)
                                    .text_color(p.fg_muted.opacity(0.45))
                                    .child("—")
                                    .into_any_element()
                            }),
                    )
                    // Col 5: Right-Aligned macOS Spring Toggle Switch (Designs 1 & 3)
                    .child(
                        div().w(px(42.)).flex_shrink_0().flex().justify_end().child(
                            spring_toggle_switch(
                                SharedString::from(format!("toggle-{rid}")),
                                rule.enabled,
                                p.accent,
                                p,
                            )
                            .test_support()
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_rule(rid, cx);
                                },
                            )),
                        ),
                    ),
            )
            .children(quick_picker)
    }

    // -------------------------------------------------------------------------
    // Right Collapsible Inspector Panel (Design 3 — Edit Rule or Create Rule)
    // -------------------------------------------------------------------------

    fn render_bundles_bar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let chips: Vec<_> = SERVICE_BUNDLES
            .iter()
            .map(|b| {
                let active = self.routes.selected_bundle_id == Some(b.id);
                let bid = b.id;
                h_flex()
                    .id(SharedString::from(format!("bundle-{bid}")))
                    .test_support()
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
                        el.bg(p.surface)
                            .border_color(p.border)
                            .text_color(p.fg_secondary)
                            .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.routes.selected_bundle_id = if this.routes.selected_bundle_id == Some(bid) {
                            None
                        } else {
                            this.routes.bundle_seq = this.routes.bundle_seq.wrapping_add(1);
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

        let group_assign = self.routes.selected_bundle_id.and_then(|bid| {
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
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(p.border_strong)
                        .bg(p.surface)
                        .items_center()
                        .gap_1()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.fg)
                        .cursor_pointer()
                        .hover(move |s| {
                            s.bg(gcol.opacity(0.14)).border_color(gcol).text_color(gcol)
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_bundle(bid, gid.clone(), cx);
                        }))
                        .child(color_dot(gcol, px(5.5)))
                        .child(format!("归入 {}", g.label))
                })
                .collect();

            Some(
                v_flex()
                    .pt_2()
                    .gap_1p5()
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.fg_muted)
                            .child(format!(
                                "将「{}」（{} 条：{}）批量加入待发布：",
                                bundle.name,
                                bundle.rules.len(),
                                bundle.desc
                            )),
                    )
                    .child(h_flex().flex_wrap().gap_1p5().children(pills)),
            )
        });

        animated_panel(
            "bundles-bar-panel",
            v_flex()
                .w_full()
                .flex_shrink_0()
                .px_4()
                .py_2p5()
                .gap_2()
                .bg(p.accent_soft.opacity(0.45))
                .border_b_1()
                .border_color(p.accent.opacity(0.22))
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_2()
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
                                        .child("常用服务包"),
                                )
                                .children(chips),
                        )
                        .child(
                            div()
                                .id("close-bundles-bar")
                                .text_xs()
                                .text_color(p.fg_muted)
                                .cursor_pointer()
                                .hover(move |s| s.text_color(p.fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.routes.bundles_open = false;
                                    this.routes.selected_bundle_id = None;
                                    cx.notify();
                                }))
                                .child("收起"),
                        ),
                )
                .children(group_assign),
        )
    }

    // -------------------------------------------------------------------------
    // On-Demand Live Surge Lookup Banner (Shown Only While Searching)
    // -------------------------------------------------------------------------
    fn render_lookup_banner(
        &self,
        clean_query: &str,
        current_override: Option<&OverrideRule>,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let query_owned = clean_query.to_string();
        let query_for_test = query_owned.clone();
        let query_for_composer = query_owned.clone();
        let rt_for_composer = self.routes.new_rule_type;
        let is_loading_live = !self.routes.new_rule_type.is_app()
            && self
                .diag.loading_query
                .as_deref()
                .is_some_and(|q| q.eq_ignore_ascii_case(clean_query));
        let last_explain = self
            .diag.history
            .iter()
            .find(|r| r.query.eq_ignore_ascii_case(clean_query));

        let (badge_text, badge_color) = if let Some(r) = current_override {
            (
                format!(
                    "已配置个人规则 · {} → {}",
                    r.value,
                    self.workspace.group_label(&r.group)
                ),
                p.accent,
            )
        } else if let Some(exp) = last_explain {
            if exp.is_ruleset_match() {
                let rs = if !exp.ruleset_name.is_empty() {
                    exp.ruleset_name.as_str()
                } else {
                    "外部规则集"
                };
                (
                    format!("命中外部规则集 · {rs} → {}", exp.policy_group),
                    p.success,
                )
            } else if exp.is_final_fallback() {
                (format!("默认兜底 FINAL → {}", exp.policy_group), p.warning)
            } else {
                (
                    format!("配置命中 · {} → {}", exp.display_rule(), exp.policy_group),
                    p.info,
                )
            }
        } else if is_loading_live {
            ("正在查询 Surge 线上实际命中…".to_string(), p.accent)
        } else {
            (
                "按回车查询线上命中，或直接点下方策略组归类".to_string(),
                p.fg_muted,
            )
        };

        let quick_groups: Vec<_> = self
            .workspace
            .groups
            .iter()
            .map(|g| {
                let is_sel = current_override.is_some_and(|r| r.group == g.id);
                let gid = g.id.clone();
                let gcol = p.group_color(&g.id);
                h_flex()
                    .id(SharedString::from(format!("lookup-assign-{}", g.id)))
                    .px_2()
                    .py(px(3.))
                    .rounded_md()
                    .border_1()
                    .items_center()
                    .gap_1()
                    .text_size(px(11.5))
                    .cursor_pointer()
                    .when(is_sel, |el| {
                        el.bg(gcol)
                            .border_color(gcol)
                            .text_color(p.accent_fg)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!is_sel, |el| {
                        el.bg(p.surface)
                            .border_color(p.border_strong)
                            .text_color(p.fg_secondary)
                            .hover(move |s| {
                                s.bg(gcol.opacity(0.12)).border_color(gcol).text_color(gcol)
                            })
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.assign_query_to_group(gid.clone(), window, cx);
                    }))
                    .when(!is_sel, |el| el.child(color_dot(gcol, px(5.5))))
                    .child(g.label.clone())
            })
            .collect();

        animated_panel(
            SharedString::from(format!("lookup-banner-{clean_query}")),
            v_flex()
                .w_full()
                .flex_shrink_0()
                .px_4()
                .py_2p5()
                .gap_2()
                .bg(p.surface_subtle)
                .border_b_1()
                .border_color(badge_color.opacity(0.32))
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
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(p.fg)
                                        .child(query_owned),
                                )
                                .child(
                                    h_flex()
                                        .px_2()
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(badge_color.opacity(0.13))
                                        .items_center()
                                        .gap_1()
                                        .when(is_loading_live, |el| {
                                            el.child(spinning_icon(
                                                "lookup-spin",
                                                px(10.5),
                                                badge_color,
                                            ))
                                        })
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(badge_color)
                                                .child(badge_text),
                                        ),
                                ),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .when(!self.routes.new_rule_type.is_app() && self.surge_cli_ready, |el| {
                                    el.child(
                                        div()
                                            .id("lookup-check-cli")
                                            .px_2()
                                            .py(px(3.))
                                            .rounded_md()
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .bg(p.surface)
                                            .text_size(px(11.))
                                            .text_color(p.accent)
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(p.accent_soft))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.run_diagnostics_for(&query_for_test, cx);
                                            }))
                                            .child("核对线上 ↵"),
                                    )
                                })
                                .child(
                                    div()
                                        .id("lookup-new-inspector")
                                        .px_2()
                                        .py(px(3.))
                                        .rounded_md()
                                        .bg(p.accent_soft)
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.accent)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(p.accent.opacity(0.20)))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_composer_with(
                                                query_for_composer.clone(),
                                                rt_for_composer,
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child("在右侧详细新建 →"),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .flex_wrap()
                        .gap_1p5()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.fg_muted)
                                .child("一键归组:"),
                        )
                        .children(quick_groups),
                ),
        )
    }
}
