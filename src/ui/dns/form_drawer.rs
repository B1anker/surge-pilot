use super::*;

impl SurgePilotApp {
    pub(super) fn render_dns_form_drawer(
        &self,
        edit_id: Option<usize>,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let d = &self.dns;
        let mono = cx.theme().mono_font_family.clone();
        let editing_entry = edit_id.and_then(|id| {
            d.active_hosts()
                .and_then(|h| h.entries.iter().find(|e| e.index == id && !e.remote))
                .cloned()
        });
        let is_edit = editing_entry.is_some();
        let raw_domain = d.form_domain.read(cx).value().trim().to_owned();
        let raw_target = d.form_target.read(cx).value().trim().to_owned();
        let display_domain = editing_entry
            .as_ref()
            .map(|e| e.name.clone())
            .unwrap_or_else(|| raw_domain.clone());

        let preview_dom = if display_domain.is_empty() {
            "*.example.com".to_string()
        } else {
            display_domain.clone()
        };
        let preview_tgt = if raw_target.is_empty() {
            if d.form_fixed {
                "127.0.0.1".to_string()
            } else {
                "server:223.5.5.5".to_string()
            }
        } else if d.form_fixed {
            raw_target.clone()
        } else {
            format!("server:{raw_target}")
        };
        let preview_line = format!("{preview_dom} = {preview_tgt}");

        let is_unchanged = editing_entry.as_ref().is_some_and(|e| {
            let cur_target = if d.form_fixed {
                raw_target.clone()
            } else {
                format!("server:{raw_target}")
            };
            e.target == cur_target && e.section == d.form_section
        });
        let available_sections = d
            .active_hosts()
            .map(Hosts::local_sections)
            .unwrap_or_default();
        let section_picker: Option<AnyElement> = if !available_sections.is_empty() {
            let mut choices: Vec<(Option<String>, String)> =
                vec![(None, "不分组（末尾）".to_string())];
            for sec in available_sections {
                choices.push((Some(sec.clone()), sec));
            }
            Some(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("所属分组"),
                    )
                    .child(h_flex().w_full().flex_wrap().gap_1p5().children(
                        choices.into_iter().enumerate().map(|(idx, (sec_opt, label))| {
                            let active = d.form_section == sec_opt;
                            let next_sec = sec_opt.clone();
                            h_flex()
                                .id(SharedString::from(format!("dns-form-sec-{idx}")))
                                .test_support()
                                .px_2()
                                .py(px(4.))
                                .rounded_lg()
                                .border_1()
                                .border_color(if active {
                                    p.accent
                                } else {
                                    p.border_strong
                                })
                                .bg(if active { p.accent_soft } else { p.canvas })
                                .items_center()
                                .gap_1()
                                .cursor_pointer()
                                .hover(move |s| s.border_color(p.accent).bg(p.accent_soft))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.dns.form_section = next_sec.clone();
                                    app.dns.form_error = None;
                                    cx.notify();
                                }))
                                .when(sec_opt.is_some(), |el| {
                                    el.child(
                                        Icon::new(IconName::Folder)
                                            .size(px(11.))
                                            .text_color(if active { p.accent } else { p.fg_muted }),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(if active { p.accent } else { p.fg_secondary })
                                        .child(label),
                                )
                        }),
                    ))
                    .into_any_element(),
            )
        } else {
            None
        };
        let has_wildcard = raw_domain.starts_with("*.");

        let header_title = if let Some(ref e) = editing_entry {
            e.name.clone()
        } else {
            "新增 Host / DNS 规则".to_string()
        };
        let header_sub = if is_edit {
            "修改该域名的指定 DNS 或固定 IP（先暂存草稿）".to_string()
        } else {
            "为指定域名配置独立 DNS 服务器或固定 IP".to_string()
        };

        let type_cards = h_flex().w_full().gap_2().children(
            [
                (false, "指定 DNS", "server:<IP> 独立解析"),
                (true, "固定 IP", "直接返回静态 IP"),
            ]
            .map(|(is_fixed, title, desc)| {
                let active = d.form_fixed == is_fixed;
                let accent_col = if is_fixed { p.success } else { p.accent };
                v_flex()
                    .id(SharedString::from(format!("dns-form-kind-{is_fixed}")))
                    .test_support()
                    .flex_1()
                    .p_2p5()
                    .gap_0p5()
                    .rounded_xl()
                    .border_1()
                    .border_color(if active { accent_col } else { p.border_strong })
                    .bg(if active {
                        accent_col.opacity(if p.is_dark { 0.16 } else { 0.08 })
                    } else {
                        p.canvas
                    })
                    .cursor_pointer()
                    .hover(move |s| s.border_color(accent_col))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.dns.form_fixed = is_fixed;
                        app.dns.form_error = None;
                        if !is_fixed && app.dns.form_target.read(cx).value().trim().is_empty() {
                            app.dns.form_target.update(cx, |inp, cx| {
                                inp.set_value("223.5.5.5", window, cx);
                            });
                        }
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(color_dot(
                                if active { accent_col } else { p.fg_muted },
                                px(6.),
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if active { accent_col } else { p.fg })
                                    .child(title),
                            ),
                    )
                    .child(div().text_size(px(10.5)).text_color(p.fg_muted).child(desc))
            }),
        );

        let quick_dns_chips: Option<AnyElement> = if !d.form_fixed {
            Some(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(p.fg_muted)
                            .child("常用公共 DNS（点选填入）"),
                    )
                    .child(
                        h_flex().w_full().flex_wrap().gap_1p5().children(
                            QUICK_PUBLIC_DNS
                                .iter()
                                .enumerate()
                                .map(|(idx, &(ip, name))| {
                                    let active = raw_target == ip;
                                    h_flex()
                                        .id(SharedString::from(format!("dns-quick-chip-{idx}")))
                                        .test_support()
                                        .px_2()
                                        .py(px(4.))
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(if active {
                                            p.accent
                                        } else {
                                            p.border_strong
                                        })
                                        .bg(if active { p.accent_soft } else { p.canvas })
                                        .items_center()
                                        .gap_1p5()
                                        .cursor_pointer()
                                        .hover(move |s| s.border_color(p.accent).bg(p.accent_soft))
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.dns.form_fixed = false;
                                            app.dns.form_error = None;
                                            app.dns.form_target.update(cx, |inp, cx| {
                                                inp.set_value(ip, window, cx);
                                            });
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .font_family(mono.clone())
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(if active { p.accent } else { p.fg })
                                                .child(ip),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.))
                                                .text_color(p.fg_muted)
                                                .child(name),
                                        )
                                }),
                        ),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        let status_card: Option<AnyElement> =
            editing_entry.as_ref().map(|entry| {
                let entry_id = entry.index;
                let enabled = entry.enabled;
                h_flex()
                    .w_full()
                    .p_3()
                    .rounded_xl()
                    .bg(p.canvas)
                    .border_1()
                    .border_color(p.border)
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child("规则状态"),
                            )
                            .child(div().text_size(px(11.)).text_color(p.fg_muted).child(
                                if enabled {
                                    "当前已启用，匹配域名时生效"
                                } else {
                                    "当前已暂停（行首注释状态）"
                                },
                            )),
                    )
                    .child(
                        spring_toggle_switch(
                            SharedString::from(format!("dns-edit-toggle-{entry_id}")),
                            enabled,
                            p.accent,
                            p,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let ids = BTreeSet::from([entry_id]);
                            let _ = app.stage_host_with_ids(
                                &ids,
                                Edit::Enable(!enabled),
                                if enabled {
                                    "已暂停该 Host 规则 · 按 ⌘S 发布".to_string()
                                } else {
                                    "已启用该 Host 规则 · 按 ⌘S 发布".to_string()
                                },
                                cx,
                            );
                        })),
                    )
                    .into_any_element()
            });

        let diag_jump_domain = editing_entry.as_ref().map(|e| e.name.clone());
        let delete_entry_id = editing_entry.as_ref().map(|e| e.index);

        v_flex()
            .id("dns-diag-drawer")
            .test_support()
            .w(px(368.))
            .h_full()
            .flex_shrink_0()
            .bg(p.surface)
            .border_l_1()
            .border_color(p.border)
            .overflow_hidden()
            // Header
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_3p5()
                    .py_3()
                    .gap_1()
                    .border_b_1()
                    .border_color(p.border)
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
                                    .min_w_0()
                                    .child(
                                        Icon::new(if is_edit {
                                            IconName::FileText
                                        } else {
                                            IconName::Plus
                                        })
                                        .size(px(14.5))
                                        .text_color(p.accent),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(header_title),
                                    ),
                            )
                            .child(
                                div()
                                    .id("dns-drawer-close")
                                    .test_support()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(p.fg_muted)
                                    .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.set_dns_drawer_open(false, cx);
                                    }))
                                    .child(Icon::new(IconName::Close).size(px(12.))),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.fg_muted)
                            .truncate()
                            .child(header_sub),
                    ),
            )
            // Scrollable Form Body
            .child(animated_inspector_content(
                SharedString::from(format!("dns-drawer-body-{}", d.drawer_seq)),
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(
                                v_flex()
                                    .w_full()
                                    .flex_shrink_0()
                                    .p_3p5()
                                    .gap_3p5()
                                    .children(status_card)
                                    // Domain Field (editable in Create mode)
                                    .when(!is_edit, |el| {
                                        el.child(
                                            v_flex()
                                                .w_full()
                                                .gap_1p5()
                                                .child(
                                                    h_flex()
                                                        .w_full()
                                                        .justify_between()
                                                        .items_center()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(p.fg)
                                                                .child("域名 / 匹配模式"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("dns-form-wildcard-toggle")
                                                                .test_support()
                                                                .px_1p5()
                                                                .py(px(1.5))
                                                                .rounded(px(5.))
                                                                .border_1()
                                                                .border_color(if has_wildcard {
                                                                    p.accent
                                                                } else {
                                                                    p.border_strong
                                                                })
                                                                .bg(if has_wildcard {
                                                                    p.accent_soft
                                                                } else {
                                                                    p.canvas
                                                                })
                                                                .text_size(px(10.))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(if has_wildcard {
                                                                    p.accent
                                                                } else {
                                                                    p.fg_muted
                                                                })
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    move |app, _, window, cx| {
                                                                        let cur = app
                                                                            .dns
                                                                            .form_domain
                                                                            .read(cx)
                                                                            .value()
                                                                            .trim()
                                                                            .to_owned();
                                                                        let next = if let Some(
                                                                            stripped,
                                                                        ) =
                                                                            cur.strip_prefix("*.")
                                                                        {
                                                                            stripped.to_string()
                                                                        } else if cur.is_empty() {
                                                                            "*.".to_string()
                                                                        } else {
                                                                            format!("*.{cur}")
                                                                        };
                                                                        app.dns.form_domain.update(
                                                                            cx,
                                                                            |inp, cx| {
                                                                                inp.set_value(
                                                                                    next, window,
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        );
                                                                        app.dns.form_error = None;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child("含子域名 *."),
                                                        ),
                                                )
                                                .child(
                                                    h_flex()
                                                        .w_full()
                                                        .h(px(34.))
                                                        .px_2p5()
                                                        .rounded_lg()
                                                        .border_1()
                                                        .border_color(p.border_strong)
                                                        .bg(p.canvas)
                                                        .items_center()
                                                        .child(
                                                            div().flex_1().child(
                                                                Input::new(&d.form_domain)
                                                                    .appearance(false),
                                                            ),
                                                        ),
                                                ),
                                        )
                                    })
                                    // Section / Group Picker (for Surge local Host comment sections)
                                    .children(section_picker)
                                    // Rule Type Cards
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child("映射类型"),
                                            )
                                            .child(type_cards),
                                    )
                                    // Target Input + Quick DNS Chips
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child(if d.form_fixed {
                                                        "目标固定 IP"
                                                    } else {
                                                        "目标 DNS 服务器 IP"
                                                    }),
                                            )
                                            .child(
                                                h_flex()
                                                    .w_full()
                                                    .h(px(34.))
                                                    .px_2p5()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(p.border_strong)
                                                    .bg(p.canvas)
                                                    .items_center()
                                                    .child(
                                                        div().flex_1().child(
                                                            Input::new(&d.form_target)
                                                                .appearance(false),
                                                        ),
                                                    ),
                                            )
                                            .children(quick_dns_chips),
                                    )
                                    // Live Surge Syntax Preview Card
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .p_2p5()
                                            .gap_1()
                                            .rounded_xl()
                                            .bg(p.accent_soft.opacity(0.65))
                                            .border_1()
                                            .border_color(p.accent.opacity(0.24))
                                            .child(
                                                div()
                                                    .text_size(px(10.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.fg_muted)
                                                    .child("写入 [Host] 草稿预览"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_family(mono.clone())
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.accent)
                                                    .truncate()
                                                    .child(preview_line),
                                            ),
                                    )
                                    // Inline Form Error Banner
                                    .when_some(d.form_error.clone(), |el, err| {
                                        el.child(
                                            h_flex()
                                                .w_full()
                                                .p_2p5()
                                                .gap_1p5()
                                                .rounded_lg()
                                                .bg(p.danger.opacity(0.10))
                                                .border_1()
                                                .border_color(p.danger.opacity(0.30))
                                                .items_center()
                                                .child(
                                                    Icon::new(IconName::CircleAlert)
                                                        .size(px(13.))
                                                        .text_color(p.danger),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .text_size(px(11.))
                                                        .text_color(p.danger)
                                                        .child(err),
                                                ),
                                        )
                                    }),
                            ),
                    )
                    // Bottom Pinned Actions
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_3p5()
                            .py_3()
                            .gap_2()
                            .border_t_1()
                            .border_color(p.border)
                            .bg(p.surface)
                            .child(
                                h_flex()
                                    .id("dns-form-submit")
                                    .test_support()
                                    .w_full()
                                    .h(px(36.))
                                    .rounded_xl()
                                    .items_center()
                                    .justify_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .when(is_edit && is_unchanged, |el| {
                                        el.bg(p.surface_subtle)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_color(p.fg_muted)
                                    })
                                    .when(!(is_edit && is_unchanged), |el| {
                                        el.bg(p.primary_bg())
                                            .text_color(p.accent_fg)
                                            .shadow(p.accent_shadows())
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(p.primary_bg_hover()))
                                            .on_click(cx.listener(|app, _, window, cx| {
                                                app.submit_dns_form(window, cx);
                                            }))
                                    })
                                    .child(Icon::new(IconName::Check).size(px(13.)))
                                    .child(if !is_edit {
                                        "添加到本地 Host 草稿"
                                    } else if is_unchanged {
                                        "表单无未保存修改"
                                    } else {
                                        "保存修改到草稿"
                                    }),
                            )
                            .when(is_edit, |el| {
                                el.child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .gap_2()
                                        .when_some(diag_jump_domain.clone(), |el, dom| {
                                            el.child(
                                                h_flex()
                                                    .id("dns-edit-run-diag")
                                                    .test_support()
                                                    .px_2p5()
                                                    .py_1p5()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(p.border_strong)
                                                    .bg(p.surface)
                                                    .items_center()
                                                    .gap_1()
                                                    .text_size(px(11.5))
                                                    .text_color(p.fg_secondary)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.bg(p.surface_hover)
                                                            .text_color(p.accent)
                                                            .border_color(p.accent)
                                                    })
                                                    .on_click(cx.listener(move |app, _, _, cx| {
                                                        app.dns_diagnose_domain(dom.clone(), cx);
                                                    }))
                                                    .child(
                                                        Icon::new(IconName::Inspector)
                                                            .size(px(12.)),
                                                    )
                                                    .child("实时诊断 DNS"),
                                            )
                                        })
                                        .when_some(delete_entry_id, |el, entry_id| {
                                            el.child(
                                                div()
                                                    .id("dns-edit-delete")
                                                    .test_support()
                                                    .px_2p5()
                                                    .py_1p5()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(if d.form_delete_confirm {
                                                        p.danger
                                                    } else {
                                                        p.danger.opacity(0.32)
                                                    })
                                                    .bg(if d.form_delete_confirm {
                                                        p.danger
                                                    } else {
                                                        p.danger.opacity(0.08)
                                                    })
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(if d.form_delete_confirm {
                                                        p.accent_fg
                                                    } else {
                                                        p.danger
                                                    })
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(move |app, _, _, cx| {
                                                        if app.dns.form_delete_confirm {
                                                            let ids = BTreeSet::from([entry_id]);
                                                            if app
                                                                .stage_host_with_ids(
                                                                    &ids,
                                                                    Edit::Remove,
                                                                    "已从本地 Host 草稿删除 · 按 ⌘S 发布"
                                                                        .to_string(),
                                                                    cx,
                                                                )
                                                                .is_ok()
                                                            {
                                                                app.set_dns_drawer_open(false, cx);
                                                            }
                                                        } else {
                                                            app.dns.form_delete_confirm = true;
                                                            cx.notify();
                                                        }
                                                    }))
                                                    .child(if d.form_delete_confirm {
                                                        "确认删除"
                                                    } else {
                                                        "删除规则"
                                                    }),
                                            )
                                        }),
                                )
                            }),
                    ),
            ))
            .into_any_element()
    }

}
