use super::style::{
    Palette, animated_inspector_content, animated_panel, color_dot, policy_badge, rule_type_tag,
    spinning_icon, spring_toggle_switch,
};
use super::*;
use crate::apps::InstalledApp;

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

        let raw_query = self.search_input.read(cx).value().trim().to_string();
        let clean_query = normalize_input(&raw_query, self.new_rule_type);
        let current_override = self
            .workspace
            .find_active_override(&clean_query, self.new_rule_type)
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
                let active = self.kind_filter == kf;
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
                        this.kind_filter = kf;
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
                    || self.filter_group_id.as_deref() == Some(g.id.as_str())
                    || g.id == "DIRECT"
                    || g.id == "REJECT"
            })
            .collect();
        group_counts.sort_by(|a, b| b.1.cmp(&a.1));

        let mut group_filter_pills: Vec<AnyElement> = Vec::new();
        let all_grp = self.filter_group_id.is_none();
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
                    this.filter_group_id = None;
                    cx.notify();
                }))
                .child("全部策略")
                .into_any_element(),
        );

        for (idx, (g, cnt)) in group_counts.iter().enumerate() {
            let sel = self.filter_group_id.as_deref() == Some(g.id.as_str());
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
                        this.filter_group_id =
                            if this.filter_group_id.as_deref() == Some(gid.as_str()) {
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

        let total_personal_hits = self.cached_total_personal_hits;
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
                        .filter_group_id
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
                            this.filter_group_id =
                                if this.filter_group_id.as_deref() == Some(gid.as_str()) {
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
                if self.only_enabled_filter && !r.enabled {
                    return false;
                }
                if let Some(ref gid) = self.filter_group_id {
                    if r.group != *gid {
                        return false;
                    }
                }
                match self.kind_filter {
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

        let has_filters = self.filter_group_id.is_some()
            || self.kind_filter != RuleKindFilter::All
            || self.only_enabled_filter;

        // On-demand Service Bundles strip
        let bundles_bar = if self.bundles_open {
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
                let prefill_rt = self.new_rule_type;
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
                                                this.filter_group_id = None;
                                                this.kind_filter = RuleKindFilter::All;
                                                this.only_enabled_filter = false;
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
                        let is_dirty = self.cached_dirty_ids.contains(&r.id);
                        self.render_rule_row(r, is_dirty, mono.clone(), p, cx)
                            .into_any_element()
                    })
                    .collect()
            };

        let inspector_drawer = if self.inspector_mounted {
            let spring = SpringAnimation::new(SpringConfig::new(420.0, 34.0, 1.0))
                .to(if self.inspector_open {
                    px(0.)
                } else {
                    px(-332.)
                })
                .from(if self.inspector_slide_from_edge {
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
                    .when(self.inspector_open, |el| {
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
                                            .border_color(if self.only_enabled_filter {
                                                p.accent
                                            } else {
                                                p.border
                                            })
                                            .bg(if self.only_enabled_filter {
                                                p.accent_soft
                                            } else {
                                                p.surface_subtle
                                            })
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if self.only_enabled_filter {
                                                p.accent
                                            } else {
                                                p.fg_muted
                                            })
                                            .cursor_pointer()
                                            .hover(move |s| s.text_color(p.fg))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.only_enabled_filter =
                                                    !this.only_enabled_filter;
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
                                                    this.filter_group_id = None;
                                                    this.kind_filter = RuleKindFilter::All;
                                                    this.only_enabled_filter = false;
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
            self.inspector_open && self.inspector_mode == Some(InspectorMode::EditRule(rid));
        let is_group_picker_open = self.editing_rule_id == Some(rid);
        let is_highlighted = self
            .highlighted_rule_value
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case(&rule.value));
        let current_group_label = self.workspace.group_label(&rule.group);
        let gcol = p.group_color(&rule.group);
        let rcol = p.rule_type_color(rule.rule_type);

        let has_sni =
            !rule.rule_type.is_app() && rule_has_flag(&rule.extra_flags, "extended-matching");
        let has_children =
            rule.rule_type.is_app() && rule_has_flag(&rule.extra_flags, "include-children");

        let app_icon = self.cached_rule_icons.get(&rid).cloned();
        let rule_hits = self.cached_rule_hits.get(&rid).copied().unwrap_or(0);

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
                SharedString::from(format!("picker-{rid}-{}", self.picker_seq)),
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
                                        this.editing_rule_id = if this.editing_rule_id == Some(rid)
                                        {
                                            None
                                        } else {
                                            this.picker_seq = this.picker_seq.wrapping_add(1);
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
    fn render_inspector(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let content: AnyElement = match self.inspector_mode {
            Some(InspectorMode::CreateRule) => {
                self.render_inspector_create(p, cx).into_any_element()
            }
            Some(InspectorMode::EditRule(rid)) => {
                if let Some(rule) = self.workspace.rules.iter().find(|r| r.id == rid) {
                    self.render_inspector_edit(rule, p, cx).into_any_element()
                } else {
                    self.render_inspector_empty(p).into_any_element()
                }
            }
            None => self.render_inspector_empty(p).into_any_element(),
        };

        v_flex()
            .id("right-inspector")
            .test_support()
            .w(px(332.))
            .h_full()
            .flex_shrink_0()
            .bg(p.surface)
            .border_l_1()
            .border_color(p.border)
            .overflow_hidden()
            .child(animated_inspector_content(
                SharedString::from(format!("insp-content-{}", self.inspector_seq)),
                v_flex().flex_1().min_h_0().w_full().child(content),
            ))
    }

    fn render_inspector_empty(&self, p: Palette) -> impl IntoElement {
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .p_6()
            .gap_2()
            .child(
                div()
                    .w(px(38.))
                    .h(px(38.))
                    .rounded_xl()
                    .bg(p.surface_subtle)
                    .border_1()
                    .border_color(p.border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::PanelRight)
                            .size(px(17.))
                            .text_color(p.fg_muted),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.fg_secondary)
                    .child("未选中规则"),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.fg_muted)
                    .text_center()
                    .child("点击左侧任意规则查看并编辑参数，或按 ⌘N 新建规则"),
            )
    }

    fn render_inspector_edit(
        &self,
        rule: &OverrideRule,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let rid = rule.id;
        let mono = cx.theme().mono_font_family.clone();
        let rcol = p.rule_type_color(self.edit_type);
        let is_staged_dirty = self.cached_dirty_ids.contains(&rid);

        let cur_val = self.edit_value_input.read(cx).value().to_string();
        let cur_note = self.edit_note_input.read(cx).value().to_string();
        let preview_line =
            format_rule_preview(self.edit_type, &cur_val, &self.edit_group, &self.edit_flags);

        let form_dirty = self.edit_type != rule.rule_type
            || cur_val.trim() != rule.value.trim()
            || self.edit_group != rule.group
            || self.edit_flags != rule.extra_flags
            || cur_note.trim() != rule.note.trim();

        let make_edit_type_btn = |rt: RuleType| {
            let active = self.edit_type == rt;
            let tc = p.rule_type_color(rt);
            h_flex()
                .id(SharedString::from(format!(
                    "insp-edit-type-{}",
                    rt.as_surge_keyword()
                )))
                .test_support()
                .flex_1()
                .px_2p5()
                .py_1p5()
                .rounded_lg()
                .border_1()
                .items_center()
                .gap_1p5()
                .text_xs()
                .cursor_pointer()
                .border_color(if active { tc } else { p.border })
                .bg(if active {
                    tc.opacity(if p.is_dark { 0.16 } else { 0.10 })
                } else {
                    p.surface_subtle
                })
                .text_color(if active { tc } else { p.fg_secondary })
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .hover(move |s| s.border_color(tc.opacity(0.6)).text_color(p.fg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_type = rt;
                    if rt.is_app() {
                        this.edit_flags =
                            set_rule_flag(&this.edit_flags, "extended-matching", false);
                        this.ensure_apps_scanned(cx);
                    } else {
                        this.edit_flags =
                            set_rule_flag(&this.edit_flags, "include-children", false);
                        this.inspector_app_picker_open = false;
                    }
                    this.edit_error = None;
                    cx.notify();
                }))
                .child(
                    Icon::new(rule_type_icon(rt))
                        .size(px(12.))
                        .text_color(if active { tc } else { p.fg_muted }),
                )
                .child(rt.short_label())
        };
        let type_grid = v_flex()
            .w_full()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .gap_1p5()
                    .child(make_edit_type_btn(RuleType::DomainSuffix))
                    .child(make_edit_type_btn(RuleType::Domain)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_1p5()
                    .child(make_edit_type_btn(RuleType::DomainKeyword))
                    .child(make_edit_type_btn(RuleType::ProcessName)),
            );

        let mut group_options: Vec<(String, String, String)> = self
            .workspace
            .groups
            .iter()
            .map(|g| (g.id.clone(), g.label.clone(), g.selected_node.clone()))
            .collect();
        if !self.edit_group.is_empty()
            && !group_options
                .iter()
                .any(|(id, _, _)| id == &self.edit_group)
        {
            group_options.push((
                self.edit_group.clone(),
                self.workspace.group_label(&self.edit_group),
                String::new(),
            ));
        }

        let selected_node_hint = group_options
            .iter()
            .find(|(id, _, _)| id == &self.edit_group)
            .map(|(_, _, node)| node.clone())
            .unwrap_or_default();

        let group_buttons: Vec<_> = group_options
            .into_iter()
            .map(|(gid, label, _)| {
                let active = self.edit_group == gid;
                let gid_click = gid.clone();
                let col = p.group_color(&gid);
                h_flex()
                    .id(SharedString::from(format!("insp-edit-grp-{gid}")))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_lg()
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
                        el.bg(p.surface_subtle)
                            .border_color(p.border)
                            .text_color(p.fg_secondary)
                            .hover(move |s| {
                                s.bg(col.opacity(0.12)).border_color(col).text_color(col)
                            })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_group = gid_click.clone();
                        this.edit_error = None;
                        cx.notify();
                    }))
                    .when(!active, |el| el.child(color_dot(col, px(5.5))))
                    .child(label)
            })
            .collect();

        let flag_name = if self.edit_type.is_app() {
            "include-children"
        } else {
            "extended-matching"
        };
        let flag_active = rule_has_flag(&self.edit_flags, flag_name);
        let flag_desc = if self.edit_type.is_app() {
            "同时匹配 App 拉起的 Helper 与子进程"
        } else {
            "同时按 TLS SNI / HTTP Host 兜底匹配"
        };

        let clean_for_test = normalize_input(&cur_val, RuleType::DomainSuffix);
        let test_explain = (!self.edit_type.is_app() && !clean_for_test.is_empty()).then(|| {
            self.diag_history
                .iter()
                .find(|d| d.query.eq_ignore_ascii_case(&clean_for_test))
                .cloned()
        });
        let test_loading = !self.edit_type.is_app()
            && self
                .diag_loading_query
                .as_deref()
                .is_some_and(|q| q.eq_ignore_ascii_case(&clean_for_test));

        let app_picker = if self.edit_type.is_app() && self.inspector_app_picker_open {
            Some(
                self.render_compact_app_picker(&cur_val, false, p, cx)
                    .into_any_element(),
            )
        } else {
            None
        };

        let header_app_icon = if self.edit_type.is_app() {
            self.resolve_app_icon(&cur_val)
                .or_else(|| self.resolve_app_icon(&rule.value))
        } else {
            None
        };

        let copy_line = preview_line.clone();
        let test_domain = clean_for_test.clone();

        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            // Inspector Header
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .min_w_0()
                            .flex_1()
                            .child(if let Some(icon) = header_app_icon {
                                div()
                                    .w(px(32.))
                                    .h(px(32.))
                                    .rounded_lg()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(img(icon).w(px(30.)).h(px(30.)).rounded_lg())
                                    .into_any_element()
                            } else {
                                div()
                                    .w(px(32.))
                                    .h(px(32.))
                                    .rounded_lg()
                                    .bg(rcol.opacity(if p.is_dark { 0.16 } else { 0.11 }))
                                    .border_1()
                                    .border_color(rcol.opacity(0.24))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(
                                        Icon::new(rule_type_icon(self.edit_type))
                                            .size(px(15.))
                                            .text_color(rcol),
                                    )
                                    .into_any_element()
                            })
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(rule.value.clone()),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.fg_muted)
                                                    .child(format!(
                                                        "规则详情 · {}",
                                                        rule.rule_type.short_label()
                                                    )),
                                            )
                                            .when(is_staged_dirty, |el| {
                                                el.child(
                                                    div()
                                                        .text_size(px(10.))
                                                        .px_1p5()
                                                        .py(px(0.5))
                                                        .rounded_full()
                                                        .bg(p.warning.opacity(0.16))
                                                        .text_color(p.warning)
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .child("待发布"),
                                                )
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("inspector-close")
                            .test_support()
                            .w(px(26.))
                            .h(px(26.))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.fg_muted)
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_inspector_open(false, cx);
                            }))
                            .child(Icon::new(IconName::Close).size(px(13.))),
                    ),
            )
            // Scrollable Inspector Fields
            .child(
                div()
                    .id("inspector-edit-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .w_full()
                            .p_4()
                            .gap_3p5()
                            // Enabled Switch Row
                            .child(
                                h_flex()
                                    .w_full()
                                    .px_3()
                                    .py_2()
                                    .rounded_lg()
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .justify_between()
                                    .items_center()
                                    .child(
                                        v_flex()
                                            .gap(px(1.))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.fg)
                                                    .child("规则状态"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.fg_muted)
                                                    .child(if rule.enabled {
                                                        "当前已启用，命中时生效"
                                                    } else {
                                                        "已暂停，将以注释保留原位"
                                                    }),
                                            ),
                                    )
                                    .child(
                                        spring_toggle_switch(
                                            SharedString::from(format!("insp-toggle-{rid}")),
                                            rule.enabled,
                                            p.accent,
                                            p,
                                        )
                                        .test_support()
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_rule(rid, cx);
                                            }),
                                        ),
                                    ),
                            )
                            // Compact Activity & Hit Telemetry Card (Visible above fold)
                            .child({
                                let rule_hits =
                                    self.cached_rule_hits.get(&rid).copied().unwrap_or(0);
                                let total_personal_hits = self.cached_total_personal_hits;
                                let max_personal_hits = self.cached_max_personal_hits;
                                let bar_frac = if rule_hits > 0 {
                                    (rule_hits as f32 / max_personal_hits as f32).clamp(0.06, 1.0)
                                } else {
                                    0.0
                                };
                                let share_pct = if total_personal_hits > 0 && rule_hits > 0 {
                                    format!(
                                        "占个人命中 {:.0}%",
                                        rule_hits as f64 / total_personal_hits as f64 * 100.0
                                    )
                                } else {
                                    "本周期暂无命中".to_string()
                                };
                                v_flex()
                                    .w_full()
                                    .px_3()
                                    .py_2()
                                    .gap_1p5()
                                    .rounded_lg()
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                h_flex()
                                                    .items_baseline()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(p.fg_secondary)
                                                            .child("近期命中"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(FontWeight::BOLD)
                                                            .font_family(mono.clone())
                                                            .text_color(if rule_hits > 0 {
                                                                p.accent
                                                            } else {
                                                                p.fg_muted
                                                            })
                                                            .child(format!("{rule_hits} 次")),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(p.fg_muted)
                                                    .child(share_pct),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(4.))
                                            .rounded_full()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border)
                                            .overflow_hidden()
                                            .when(bar_frac > 0.0, |el| {
                                                el.child(
                                                    div()
                                                        .h_full()
                                                        .w(relative(bar_frac))
                                                        .rounded_full()
                                                        .bg(p.accent),
                                                )
                                            }),
                                    )
                            })
                            // Rule Type Selector
                            .child(
                                v_flex()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg_secondary)
                                            .child("规则类型"),
                                    )
                                    .child(type_grid),
                            )
                            // Pattern Value
                            .child(
                                v_flex()
                                    .gap_1p5()
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg_secondary)
                                                    .child(if self.edit_type.is_app() {
                                                        "App 路径或进程名"
                                                    } else {
                                                        "匹配目标"
                                                    }),
                                            )
                                            .when(self.edit_type.is_app(), |el| {
                                                el.child(
                                                    div()
                                                        .id("insp-pick-app-toggle")
                                                        .test_support()
                                                        .text_size(px(11.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(p.accent)
                                                        .cursor_pointer()
                                                        .hover(move |s| s.opacity(0.8))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.inspector_app_picker_open =
                                                                !this.inspector_app_picker_open;
                                                            if this.inspector_app_picker_open {
                                                                this.ensure_apps_scanned(cx);
                                                            }
                                                            cx.notify();
                                                        }))
                                                        .child(if self.inspector_app_picker_open {
                                                            "收起本机 App"
                                                        } else {
                                                            "选择本机 App"
                                                        }),
                                                )
                                            }),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .h(px(34.))
                                            .items_center()
                                            .px_2p5()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .bg(p.surface_subtle)
                                            .child(
                                                div().flex_1().child(
                                                    Input::new(&self.edit_value_input)
                                                        .appearance(false),
                                                ),
                                            ),
                                    )
                                    .children(app_picker),
                            )
                            // Policy Group Selector
                            .child(
                                v_flex()
                                    .gap_1p5()
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg_secondary)
                                                    .child("目标策略组"),
                                            )
                                            .when(!selected_node_hint.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(p.fg_muted)
                                                        .max_w(px(170.))
                                                        .truncate()
                                                        .child(selected_node_hint),
                                                )
                                            }),
                                    )
                                    .child(h_flex().flex_wrap().gap_1p5().children(group_buttons)),
                            )
                            // Matching Flag Card
                            .child(
                                h_flex()
                                    .w_full()
                                    .px_3()
                                    .py_2()
                                    .rounded_lg()
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(if flag_active {
                                        p.accent.opacity(0.35)
                                    } else {
                                        p.border
                                    })
                                    .justify_between()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        v_flex()
                                            .gap(px(1.))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_family(mono.clone())
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.fg)
                                                    .child(flag_name),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.fg_muted)
                                                    .child(flag_desc),
                                            ),
                                    )
                                    .child(
                                        spring_toggle_switch(
                                            SharedString::from(format!("insp-flag-{rid}")),
                                            flag_active,
                                            p.accent,
                                            p,
                                        )
                                        .test_support()
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                let next =
                                                    !rule_has_flag(&this.edit_flags, flag_name);
                                                this.edit_flags = set_rule_flag(
                                                    &this.edit_flags,
                                                    flag_name,
                                                    next,
                                                );
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            )
                            // Notes
                            .child(
                                v_flex()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg_secondary)
                                            .child("备注"),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .h(px(34.))
                                            .items_center()
                                            .px_2p5()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .bg(p.surface_subtle)
                                            .child(div().flex_1().child(
                                                Input::new(&self.edit_note_input).appearance(false),
                                            )),
                                    ),
                            )
                            // Surge Rule Syntax Preview
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg_muted)
                                            .child("规则语法预览"),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .px_2p5()
                                            .py_2()
                                            .rounded_lg()
                                            .bg(p.canvas)
                                            .border_1()
                                            .border_color(p.border)
                                            .font_family(mono)
                                            .text_size(px(11.))
                                            .text_color(p.fg_secondary)
                                            .whitespace_normal()
                                            .child(preview_line),
                                    ),
                            )
                            // Inline Live Test Result (if tested)
                            .when(test_loading, |el| {
                                el.child(
                                    h_flex()
                                        .w_full()
                                        .px_3()
                                        .py_2()
                                        .rounded_lg()
                                        .bg(p.accent_soft)
                                        .items_center()
                                        .gap_2()
                                        .child(spinning_icon("insp-test-spin", px(12.), p.accent))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.accent)
                                                .child("正在查询 Surge 线上实际命中…"),
                                        ),
                                )
                            })
                            .when_some(test_explain.flatten(), |el, exp| {
                                let pg_col = p.group_color(&exp.policy_group);
                                el.child(
                                    v_flex()
                                        .w_full()
                                        .p_2p5()
                                        .gap_1p5()
                                        .rounded_lg()
                                        .bg(p.surface_subtle)
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .child(
                                            h_flex()
                                                .justify_between()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.fg)
                                                        .child("Surge 实时命中"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .text_color(p.fg_muted)
                                                        .child(exp.duration.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.fg_secondary)
                                                .truncate()
                                                .child(exp.display_rule()),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_1p5()
                                                .child(policy_badge(
                                                    exp.policy_group.clone(),
                                                    pg_col,
                                                    p,
                                                ))
                                                .when(!exp.final_node.is_empty(), |el| {
                                                    el.child(
                                                        Icon::new(IconName::ArrowRight)
                                                            .size(px(11.))
                                                            .text_color(p.fg_muted),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(p.fg)
                                                            .truncate()
                                                            .child(exp.final_node.clone()),
                                                    )
                                                }),
                                        ),
                                )
                            })
                            .when_some(self.edit_error.clone(), |el, err| {
                                el.child(
                                    h_flex()
                                        .px_2p5()
                                        .py_2()
                                        .rounded_lg()
                                        .bg(p.danger.opacity(0.10))
                                        .border_1()
                                        .border_color(p.danger.opacity(0.25))
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Icon::new(IconName::CircleAlert)
                                                .size(px(12.5))
                                                .text_color(p.danger),
                                        )
                                        .child(div().text_xs().text_color(p.danger).child(err)),
                                )
                            }),
                    ),
            )
            // Sticky Bottom Action Bar (Design 3)
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(p.border)
                    .bg(p.surface_subtle)
                    .child(
                        h_flex()
                            .id("insp-save-edit")
                            .test_support()
                            .w_full()
                            .h(px(32.))
                            .rounded_lg()
                            .items_center()
                            .justify_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(form_dirty, |el| {
                                el.bg(p.primary_bg())
                                    .text_color(p.accent_fg)
                                    .shadow(p.accent_shadows())
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.primary_bg_hover()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_rule_edit(cx);
                                    }))
                            })
                            .when(!form_dirty, |el| {
                                el.bg(p.surface)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_color(p.fg_muted)
                            })
                            .child(
                                Icon::new(IconName::Check)
                                    .size(px(12.5))
                                    .text_color(if form_dirty { p.accent_fg } else { p.fg_muted }),
                            )
                            .child(if form_dirty {
                                "应用修改到待发布"
                            } else {
                                "表单无未保存修改"
                            }),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .when(
                                        !self.edit_type.is_app()
                                            && !test_domain.is_empty()
                                            && self.surge_cli_ready,
                                        |el| {
                                            let td = test_domain.clone();
                                            el.child(
                                                div()
                                                    .id("insp-test-rule")
                                                    .test_support()
                                                    .px_2p5()
                                                    .py_1()
                                                    .rounded_md()
                                                    .border_1()
                                                    .border_color(p.border_strong)
                                                    .bg(p.surface)
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.fg_secondary)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.bg(p.surface_hover)
                                                            .text_color(p.fg)
                                                            .border_color(p.accent)
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.run_diagnostics_for(&td, cx);
                                                    }))
                                                    .child("测试命中"),
                                            )
                                        },
                                    )
                                    .child(
                                        div()
                                            .id("insp-copy-rule")
                                            .test_support()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .bg(p.surface)
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg_secondary)
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.copy_single_rule(copy_line.clone(), cx);
                                            }))
                                            .child("复制语法"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("insp-delete-rule")
                                    .test_support()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.danger)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.danger.opacity(0.10)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.delete_rule(rid, window, cx);
                                    }))
                                    .child("删除规则"),
                            ),
                    ),
            )
    }

    fn render_inspector_create(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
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

        let make_comp_type_btn = |rt: RuleType| {
            let active = self.composer_type == rt;
            let tc = p.rule_type_color(rt);
            h_flex()
                .id(SharedString::from(format!(
                    "comp-type-{}",
                    rt.as_surge_keyword()
                )))
                .test_support()
                .flex_1()
                .px_2p5()
                .py_1p5()
                .rounded_lg()
                .border_1()
                .items_center()
                .gap_1p5()
                .text_xs()
                .cursor_pointer()
                .border_color(if active { tc } else { p.border })
                .bg(if active {
                    tc.opacity(if p.is_dark { 0.16 } else { 0.10 })
                } else {
                    p.surface_subtle
                })
                .text_color(if active { tc } else { p.fg_secondary })
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .hover(move |s| s.border_color(tc.opacity(0.6)).text_color(p.fg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_composer_type(rt, cx);
                }))
                .child(
                    Icon::new(rule_type_icon(rt))
                        .size(px(12.))
                        .text_color(if active { tc } else { p.fg_muted }),
                )
                .child(rt.short_label())
        };
        let comp_type_grid = v_flex()
            .w_full()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .gap_1p5()
                    .child(make_comp_type_btn(RuleType::DomainSuffix))
                    .child(make_comp_type_btn(RuleType::Domain)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_1p5()
                    .child(make_comp_type_btn(RuleType::DomainKeyword))
                    .child(make_comp_type_btn(RuleType::ProcessName)),
            );

        let group_buttons: Vec<_> = self
            .workspace
            .groups
            .iter()
            .map(|g| {
                let active = self.composer_group == g.id;
                let gid = g.id.clone();
                let col = p.group_color(&g.id);
                h_flex()
                    .id(SharedString::from(format!("comp-grp-{}", g.id)))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_lg()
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
                        el.bg(p.surface_subtle)
                            .border_color(p.border)
                            .text_color(p.fg_secondary)
                            .hover(move |s| {
                                s.bg(col.opacity(0.12)).border_color(col).text_color(col)
                            })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.composer_group = gid.clone();
                        this.composer_error = None;
                        cx.notify();
                    }))
                    .when(!active, |el| el.child(color_dot(col, px(5.5))))
                    .child(g.label.clone())
            })
            .collect();

        let flag_name = if self.composer_type.is_app() {
            "include-children"
        } else {
            "extended-matching"
        };
        let flag_active = rule_has_flag(&self.composer_flags, flag_name);
        let flag_desc = if self.composer_type.is_app() {
            "同时匹配 App 拉起的 Helper 与子进程"
        } else {
            "同时按 TLS SNI / HTTP Host 兜底匹配"
        };

        let app_picker = if self.composer_type.is_app() {
            Some(
                self.render_compact_app_picker(&val_text, true, p, cx)
                    .into_any_element(),
            )
        } else {
            None
        };

        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            // Header
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .justify_between()
                    .items_center()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .w(px(30.))
                                    .h(px(30.))
                                    .rounded_lg()
                                    .bg(p.primary_bg())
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
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(p.fg)
                                            .child("新建分流规则"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.fg_muted)
                                            .child("添加后进入待发布队列 · ⌘S 发布"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("comp-close")
                            .test_support()
                            .w(px(26.))
                            .h(px(26.))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.fg_muted)
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.composer_error = None;
                                this.set_inspector_open(false, cx);
                            }))
                            .child(Icon::new(IconName::Close).size(px(13.))),
                    ),
            )
            // Body
            .child(
                div()
                    .id("inspector-create-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .w_full()
                            .p_4()
                            .gap_3p5()
                            .child(
                                v_flex()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg_secondary)
                                            .child("1. 匹配类型"),
                                    )
                                    .child(comp_type_grid),
                            )
                            .child(
                                v_flex()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg_secondary)
                                            .child("2. 匹配目标"),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .h(px(34.))
                                            .items_center()
                                            .px_2p5()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(if !clean_val.is_empty() {
                                                p.accent.opacity(0.6)
                                            } else {
                                                p.border_strong
                                            })
                                            .bg(p.surface_subtle)
                                            .child(
                                                div().flex_1().child(
                                                    Input::new(&self.composer_value_input)
                                                        .appearance(false),
                                                ),
                                            ),
                                    )
                                    .children(app_picker),
                            )
                            .child(
                                v_flex()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg_secondary)
                                            .child("3. 目标策略组"),
                                    )
                                    .child(h_flex().flex_wrap().gap_1p5().children(group_buttons)),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .px_3()
                                    .py_2()
                                    .rounded_lg()
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .justify_between()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        v_flex()
                                            .gap(px(1.))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_family(mono.clone())
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.fg)
                                                    .child(flag_name),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.fg_muted)
                                                    .child(flag_desc),
                                            ),
                                    )
                                    .child(
                                        spring_toggle_switch(
                                            "comp-flag-toggle",
                                            flag_active,
                                            p.accent,
                                            p,
                                        )
                                        .test_support()
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                let next =
                                                    !rule_has_flag(&this.composer_flags, flag_name);
                                                this.composer_flags = set_rule_flag(
                                                    &this.composer_flags,
                                                    flag_name,
                                                    next,
                                                );
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg_secondary)
                                            .child("备注（可选）"),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .h(px(34.))
                                            .items_center()
                                            .px_2p5()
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
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg_muted)
                                            .child("将写入规则"),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .px_2p5()
                                            .py_2()
                                            .rounded_lg()
                                            .bg(p.canvas)
                                            .border_1()
                                            .border_color(p.border)
                                            .font_family(mono)
                                            .text_size(px(11.))
                                            .text_color(if can_submit { p.fg } else { p.fg_muted })
                                            .whitespace_normal()
                                            .child(preview_line),
                                    ),
                            )
                            .when_some(self.composer_error.clone(), |el, err| {
                                el.child(
                                    h_flex()
                                        .px_2p5()
                                        .py_2()
                                        .rounded_lg()
                                        .bg(p.danger.opacity(0.10))
                                        .border_1()
                                        .border_color(p.danger.opacity(0.25))
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Icon::new(IconName::CircleAlert)
                                                .size(px(12.5))
                                                .text_color(p.danger),
                                        )
                                        .child(div().text_xs().text_color(p.danger).child(err)),
                                )
                            }),
                    ),
            )
            // Sticky Footer
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(p.border)
                    .bg(p.surface_subtle)
                    .child(
                        div()
                            .id("comp-cancel")
                            .test_support()
                            .px_3()
                            .h(px(32.))
                            .rounded_lg()
                            .border_1()
                            .border_color(p.border_strong)
                            .bg(p.surface)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_secondary)
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.composer_error = None;
                                this.set_inspector_open(false, cx);
                            }))
                            .child("取消"),
                    )
                    .child(
                        h_flex()
                            .id("comp-submit")
                            .test_support()
                            .flex_1()
                            .h(px(32.))
                            .rounded_lg()
                            .items_center()
                            .justify_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(can_submit, |el| {
                                el.bg(p.primary_bg())
                                    .text_color(p.accent_fg)
                                    .shadow(p.accent_shadows())
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.primary_bg_hover()))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_composer(window, cx);
                                    }))
                            })
                            .when(!can_submit, |el| {
                                el.bg(p.surface)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_color(p.fg_muted)
                            })
                            .child(
                                Icon::new(IconName::Plus)
                                    .size(px(12.5))
                                    .text_color(if can_submit { p.accent_fg } else { p.fg_muted }),
                            )
                            .child("添加到待发布"),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // Compact Installed App Picker inside Inspector
    // -------------------------------------------------------------------------
    fn render_compact_app_picker(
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
            .take(40)
            .collect();
        let prefix = if for_composer { "comp-app" } else { "edit-app" };

        let rows: Vec<AnyElement> = apps
            .into_iter()
            .map(|(idx, app)| {
                let path_value = app.bundle_path.clone();
                let exe_value = app.executable.clone();
                h_flex()
                    .w_full()
                    .px_2p5()
                    .py_1p5()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(p.border)
                    .hover(move |s| s.bg(p.surface_hover))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(
                                if let Some(icon) = self.resolve_app_icon(&app.bundle_path) {
                                    img(icon)
                                        .w(px(22.))
                                        .h(px(22.))
                                        .rounded(px(5.))
                                        .flex_shrink_0()
                                        .into_any_element()
                                } else {
                                    div()
                                        .w(px(22.))
                                        .h(px(22.))
                                        .rounded(px(5.))
                                        .bg(p.violet.opacity(0.12))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .child(
                                            Icon::new(IconName::Cpu)
                                                .size(px(11.5))
                                                .text_color(p.violet),
                                        )
                                        .into_any_element()
                                },
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(app.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(p.fg_muted)
                                            .truncate()
                                            .child(app.executable.clone()),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("{prefix}-path-{idx}")))
                                    .px_1p5()
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(p.violet.opacity(0.12))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.violet)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.violet.opacity(0.22)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if for_composer {
                                            this.composer_value_input.update(cx, |inp, cx| {
                                                inp.set_value(path_value.clone(), window, cx)
                                            });
                                        } else {
                                            this.edit_value_input.update(cx, |inp, cx| {
                                                inp.set_value(path_value.clone(), window, cx)
                                            });
                                            this.inspector_app_picker_open = false;
                                        }
                                        cx.notify();
                                    }))
                                    .child("路径"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("{prefix}-exe-{idx}")))
                                    .px_1p5()
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_size(px(10.5))
                                    .text_color(p.fg_secondary)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if for_composer {
                                            this.composer_value_input.update(cx, |inp, cx| {
                                                inp.set_value(exe_value.clone(), window, cx)
                                            });
                                        } else {
                                            this.edit_value_input.update(cx, |inp, cx| {
                                                inp.set_value(exe_value.clone(), window, cx)
                                            });
                                            this.inspector_app_picker_open = false;
                                        }
                                        cx.notify();
                                    }))
                                    .child("进程名"),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        v_flex()
            .w_full()
            .rounded_lg()
            .border_1()
            .border_color(p.border_strong)
            .bg(p.surface)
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
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_secondary)
                            .child(if self.apps_scanning {
                                "正在扫描本机 App…".to_string()
                            } else {
                                format!("本机 App ({})", self.installed_apps.len())
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("{prefix}-rescan")))
                            .text_size(px(10.5))
                            .text_color(p.accent)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.rescan_apps(cx)))
                            .child("重扫"),
                    ),
            )
            .when(rows.is_empty(), |el| {
                el.child(div().p_3().text_size(px(11.)).text_color(p.fg_muted).child(
                    if self.apps_scanning {
                        if cfg!(target_os = "macos") {
                            "正在读取 /Applications…"
                        } else {
                            "正在扫描已安装应用与运行进程…"
                        }
                    } else {
                        "没有匹配的本机 App"
                    },
                ))
            })
            .when(!rows.is_empty(), |el| {
                el.child(
                    div()
                        .id(SharedString::from(format!("{prefix}-list")))
                        .w_full()
                        .max_h(px(164.))
                        .overflow_y_scrollbar()
                        .child(v_flex().w_full().children(rows)),
                )
            })
    }

    // -------------------------------------------------------------------------
    // On-Demand Service Bundles Drawer (Opened from Toolbar `服务包`)
    // -------------------------------------------------------------------------
    fn render_bundles_bar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let chips: Vec<_> = SERVICE_BUNDLES
            .iter()
            .map(|b| {
                let active = self.selected_bundle_id == Some(b.id);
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

        let group_assign = self.selected_bundle_id.and_then(|bid| {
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
                                    this.bundles_open = false;
                                    this.selected_bundle_id = None;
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
                                .when(!self.new_rule_type.is_app() && self.surge_cli_ready, |el| {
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
