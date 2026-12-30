use super::*;

impl SurgePilotApp {
    pub(super) fn render_inspector(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let content: AnyElement = match self.routes.inspector_mode {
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
                SharedString::from(format!("insp-content-{}", self.routes.inspector_seq)),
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
        let rcol = p.rule_type_color(self.routes.edit_type);
        let is_staged_dirty = self.routes.cached_dirty_ids.contains(&rid);

        let cur_val = self.routes.edit_value_input.read(cx).value().to_string();
        let cur_note = self.routes.edit_note_input.read(cx).value().to_string();
        let preview_line =
            format_rule_preview(self.routes.edit_type, &cur_val, &self.routes.edit_group, &self.routes.edit_flags);

        let form_dirty = self.routes.edit_type != rule.rule_type
            || cur_val.trim() != rule.value.trim()
            || self.routes.edit_group != rule.group
            || self.routes.edit_flags != rule.extra_flags
            || cur_note.trim() != rule.note.trim();

        let make_edit_type_btn = |rt: RuleType| {
            let active = self.routes.edit_type == rt;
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
                    this.routes.edit_type = rt;
                    if rt.is_app() {
                        this.routes.edit_flags =
                            set_rule_flag(&this.routes.edit_flags, "extended-matching", false);
                        this.ensure_apps_scanned(cx);
                    } else {
                        this.routes.edit_flags =
                            set_rule_flag(&this.routes.edit_flags, "include-children", false);
                        this.routes.inspector_app_picker_open = false;
                    }
                    this.routes.edit_error = None;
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
        if !self.routes.edit_group.is_empty()
            && !group_options
                .iter()
                .any(|(id, _, _)| id == &self.routes.edit_group)
        {
            group_options.push((
                self.routes.edit_group.clone(),
                self.workspace.group_label(&self.routes.edit_group),
                String::new(),
            ));
        }

        let selected_node_hint = group_options
            .iter()
            .find(|(id, _, _)| id == &self.routes.edit_group)
            .map(|(_, _, node)| node.clone())
            .unwrap_or_default();

        let group_buttons: Vec<_> = group_options
            .into_iter()
            .map(|(gid, label, _)| {
                let active = self.routes.edit_group == gid;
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
                        this.routes.edit_group = gid_click.clone();
                        this.routes.edit_error = None;
                        cx.notify();
                    }))
                    .when(!active, |el| el.child(color_dot(col, px(5.5))))
                    .child(label)
            })
            .collect();

        let flag_name = if self.routes.edit_type.is_app() {
            "include-children"
        } else {
            "extended-matching"
        };
        let flag_active = rule_has_flag(&self.routes.edit_flags, flag_name);
        let flag_desc = if self.routes.edit_type.is_app() {
            "同时匹配 App 拉起的 Helper 与子进程"
        } else {
            "同时按 TLS SNI / HTTP Host 兜底匹配"
        };

        let clean_for_test = normalize_input(&cur_val, RuleType::DomainSuffix);
        let test_explain = (!self.routes.edit_type.is_app() && !clean_for_test.is_empty()).then(|| {
            self.diag.history
                .iter()
                .find(|d| d.query.eq_ignore_ascii_case(&clean_for_test))
                .cloned()
        });
        let test_loading = !self.routes.edit_type.is_app()
            && self
                .diag.loading_query
                .as_deref()
                .is_some_and(|q| q.eq_ignore_ascii_case(&clean_for_test));

        let app_picker = if self.routes.edit_type.is_app() && self.routes.inspector_app_picker_open {
            Some(
                self.render_compact_app_picker(&cur_val, false, p, cx)
                    .into_any_element(),
            )
        } else {
            None
        };

        let header_app_icon = if self.routes.edit_type.is_app() {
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
                                        Icon::new(rule_type_icon(self.routes.edit_type))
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
                                    self.routes.cached_rule_hits.get(&rid).copied().unwrap_or(0);
                                let total_personal_hits = self.routes.cached_total_personal_hits;
                                let max_personal_hits = self.routes.cached_max_personal_hits;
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
                                                    .child(if self.routes.edit_type.is_app() {
                                                        "App 路径或进程名"
                                                    } else {
                                                        "匹配目标"
                                                    }),
                                            )
                                            .when(self.routes.edit_type.is_app(), |el| {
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
                                                            this.routes.inspector_app_picker_open =
                                                                !this.routes.inspector_app_picker_open;
                                                            if this.routes.inspector_app_picker_open {
                                                                this.ensure_apps_scanned(cx);
                                                            }
                                                            cx.notify();
                                                        }))
                                                        .child(if self.routes.inspector_app_picker_open {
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
                                                    Input::new(&self.routes.edit_value_input)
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
                                                    !rule_has_flag(&this.routes.edit_flags, flag_name);
                                                this.routes.edit_flags = set_rule_flag(
                                                    &this.routes.edit_flags,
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
                                                Input::new(&self.routes.edit_note_input).appearance(false),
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
                            .when_some(self.routes.edit_error.clone(), |el, err| {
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
                                        !self.routes.edit_type.is_app()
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
        let val_text = self.routes.composer_value_input.read(cx).value().to_string();
        let clean_val = normalize_input(&val_text, self.routes.composer_type);
        let preview_line = format_rule_preview(
            self.routes.composer_type,
            &val_text,
            &self.routes.composer_group,
            &self.routes.composer_flags,
        );
        let can_submit = !clean_val.is_empty() && !self.routes.composer_group.is_empty() && !self.busy;

        let make_comp_type_btn = |rt: RuleType| {
            let active = self.routes.composer_type == rt;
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
                let active = self.routes.composer_group == g.id;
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
                        this.routes.composer_group = gid.clone();
                        this.routes.composer_error = None;
                        cx.notify();
                    }))
                    .when(!active, |el| el.child(color_dot(col, px(5.5))))
                    .child(g.label.clone())
            })
            .collect();

        let flag_name = if self.routes.composer_type.is_app() {
            "include-children"
        } else {
            "extended-matching"
        };
        let flag_active = rule_has_flag(&self.routes.composer_flags, flag_name);
        let flag_desc = if self.routes.composer_type.is_app() {
            "同时匹配 App 拉起的 Helper 与子进程"
        } else {
            "同时按 TLS SNI / HTTP Host 兜底匹配"
        };

        let app_picker = if self.routes.composer_type.is_app() {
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
                                this.routes.composer_error = None;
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
                                                    Input::new(&self.routes.composer_value_input)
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
                                                    !rule_has_flag(&this.routes.composer_flags, flag_name);
                                                this.routes.composer_flags = set_rule_flag(
                                                    &this.routes.composer_flags,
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
                                                    Input::new(&self.routes.composer_note_input)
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
                            .when_some(self.routes.composer_error.clone(), |el, err| {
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
                                this.routes.composer_error = None;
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
}
