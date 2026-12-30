use super::*;

impl SurgePilotApp {
    pub(super) fn render_resource_inspector(
        &self,
        p: Palette,
        now_ts: u64,
        r: &ExternalResource,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mono = cx.theme().mono_font_family.clone();
        let st = self.subs.effective_state(r, self.ext_loading);
        let is_updating = matches!(st, ResourceSyncState::Updating);
        let is_masked = self.subs.is_masked_for(&r.id);
        let display_source = r.display_source(is_masked);

        let editing_link = self
            .subs
            .replacement
            .as_ref()
            .is_some_and(|(id, _)| id == &r.id);
        let rid_eye = r.id.clone();
        let rid_copy = r.id.clone();
        let rid_finder = r.id.clone();
        let rid_editor = r.id.clone();
        let rid_update = r.id.clone();
        let rid_retry = r.id.clone();

        let preview = if self.subs.cached_preview_id.as_deref() == Some(r.id.as_str()) {
            self.subs.cached_preview.as_ref()
        } else {
            None
        };
        let sample_domain = preview
            .and_then(|res| res.as_ref().ok())
            .and_then(|pr| pr.sample_domain.clone());

        let policy_pills: Vec<AnyElement> = r
            .bound_policies
            .iter()
            .enumerate()
            .map(|(i, pol)| {
                let gcol = p.group_color(pol);
                let pol_click = pol.clone();
                let is_proxy = r.is_proxy_source();
                let title = r.title.clone();
                h_flex()
                    .id(SharedString::from(format!("insp-pol-{i}")))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(gcol.opacity(0.32))
                    .bg(gcol.opacity(0.11))
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .hover(move |s| s.bg(gcol.opacity(0.20)).border_color(gcol))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if is_proxy {
                            this.jump_to_policy_group(pol_click.clone(), cx);
                        } else {
                            this.jump_to_routes_for_policy(
                                pol_click.clone(),
                                title.clone(),
                                window,
                                cx,
                            );
                        }
                    }))
                    .child(color_dot(gcol, px(6.)))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gcol)
                            .child(pol.clone()),
                    )
                    .into_any_element()
            })
            .collect();

        let primary_btn_label = if is_updating {
            "正在更新…"
        } else if matches!(st, ResourceSyncState::Failed { .. }) {
            "重试更新此资源"
        } else if r.is_local {
            "重新加载本地列表"
        } else if r.is_proxy_source() {
            "立即更新此订阅"
        } else {
            "立即更新此规则集"
        };

        let first_policy = r.bound_policies.first().cloned();
        let is_first_policy_builtin = first_policy
            .as_deref()
            .is_some_and(|g| g == "DIRECT" || g == "REJECT");

        let preview_section = self.render_inspector_preview_section(p, r, preview, &mono, cx);

        div()
            .w(px(312.))
            .flex_shrink_0()
            .h_full()
            .child(animated_panel(
                SharedString::from(format!("subs-insp-{}", self.subs.select_seq)),
                card(p)
                    .h_full()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    // Inspector Header
                    .child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_3()
                            .py_2p5()
                            .justify_between()
                            .items_start()
                            .gap_2()
                            .bg(p.surface_subtle)
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(r.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .truncate()
                                            .child(r.kind_subtitle.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .id("subs-close-inspector")
                                    .test_support()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border)
                                    .bg(p.surface)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.subs.replacement = None;
                                        this.subs.inspector_open = false;
                                        cx.notify();
                                    }))
                                    .child(
                                        Icon::new(IconName::ChevronRight)
                                            .size(px(13.))
                                            .text_color(p.fg_muted),
                                    ),
                            ),
                    )
                    // Inspector Scrollable Body
                    .child(
                        div()
                            .id("subs-inspector-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(
                                v_flex()
                                    .w_full()
                                    .flex_shrink_0()
                                    .p_3()
                                    .gap_2p5()
                                    // Conditional Failed / Stale banner (compact!)
                                    .when_some(
                                        match &st {
                                            _ if editing_link => None,
                                            ResourceSyncState::Failed { message } => {
                                                Some((true, message.clone()))
                                            }
                                            ResourceSyncState::Stale { days } => {
                                                Some((false, format!("已 {days} 天未更新，建议同步")))
                                            }
                                            _ => None,
                                        },
                                        |el, (is_err, msg)| {
                                            let col = if is_err { p.danger } else { p.warning };
                                            el.child(
                                                v_flex()
                                                    .w_full()
                                                    .px_2p5()
                                                    .py_1p5()
                                                    .gap_1()
                                                    .rounded_lg()
                                                    .bg(col.opacity(0.11))
                                                    .border_1()
                                                    .border_color(col.opacity(0.32))
                                                    .child(
                                                        h_flex()
                                                            .items_center()
                                                            .justify_between()
                                                            .gap_2()
                                                            .child(
                                                                h_flex()
                                                                    .items_center()
                                                                    .gap_1p5()
                                                                    .min_w_0()
                                                                    .flex_1()
                                                                    .child(
                                                                        Icon::new(if is_err {
                                                                            IconName::CircleAlert
                                                                        } else {
                                                                            IconName::TriangleAlert
                                                                        })
                                                                        .size(px(12.))
                                                                        .text_color(col),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .text_xs()
                                                                            .font_weight(
                                                                                FontWeight::MEDIUM,
                                                                            )
                                                                            .text_color(col)
                                                                            .truncate()
                                                                            .child(if is_err {
                                                                                "更新异常".to_string()
                                                                            } else {
                                                                                msg.clone()
                                                                            }),
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .id("insp-banner-retry")
                                                                    .test_support()
                                                                    .px_2()
                                                                    .py_0p5()
                                                                    .rounded_md()
                                                                    .bg(col)
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(p.accent_fg)
                                                                    .flex_shrink_0()
                                                                    .cursor_pointer()
                                                                    .on_click(cx.listener(
                                                                        move |this, _, _, cx| {
                                                                            this.refresh_single_resource(
                                                                                rid_retry.clone(),
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ))
                                                                    .child(if is_err {
                                                                        "重试"
                                                                    } else {
                                                                        "更新"
                                                                    }),
                                                            ),
                                                    )
                                                    .when(is_err, |e| {
                                                        e.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(col)
                                                                .whitespace_normal()
                                                                .child(msg),
                                                        )
                                                    }),
                                            )
                                        },
                                    )
                                    // Section 1: Source URL / Local Path + Copy / Eye / Finder / Editor
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .gap_1p5()
                                            .child(
                                                h_flex()
                                                    .justify_between()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(p.fg_secondary)
                                                            .child(if r.is_local {
                                                                "本地文件路径"
                                                            } else if r.is_proxy_source() {
                                                                "订阅链接"
                                                            } else {
                                                                "规则集链接"
                                                            }),
                                                    )
                                                    .when(!r.is_local, |el| {
                                                        el.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(if is_masked {
                                                                    p.fg_muted
                                                                } else {
                                                                    p.warning
                                                                })
                                                                .child(if is_masked {
                                                                    "隐私已隐藏"
                                                                } else {
                                                                    "明文显示中"
                                                                }),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                h_flex()
                                                    .w_full()
                                                    .px_2p5()
                                                    .py_1p5()
                                                    .gap_1()
                                                    .rounded_lg()
                                                    .bg(p.surface_subtle)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .font_family(mono.clone())
                                                            .text_xs()
                                                            .text_color(p.fg_secondary)
                                                            .when(is_masked, |e| e.truncate())
                                                            .when(!is_masked, |e| {
                                                                e.whitespace_normal()
                                                            })
                                                            .child(display_source),
                                                    )
                                                    .when(!r.is_local, |el| {
                                                        el.child(
                                                            div()
                                                                .id("insp-toggle-eye")
                                                                .test_support()
                                                                .w(px(24.))
                                                                .h(px(24.))
                                                                .rounded_md()
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .flex_shrink_0()
                                                                .cursor_pointer()
                                                                .hover(move |s| {
                                                                    s.bg(p.surface_hover)
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.toggle_single_link_visibility(
                                                                            rid_eye.clone(),
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    Icon::new(if is_masked {
                                                                        IconName::Eye
                                                                    } else {
                                                                        IconName::EyeOff
                                                                    })
                                                                    .size(px(13.))
                                                                    .text_color(p.fg_muted),
                                                                ),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .id("insp-copy-source")
                                                            .test_support()
                                                            .w(px(24.))
                                                            .h(px(24.))
                                                            .rounded_md()
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .flex_shrink_0()
                                                            .cursor_pointer()
                                                            .hover(move |s| s.bg(p.surface_hover))
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.copy_resource_source(
                                                                        &rid_copy, cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(
                                                                Icon::new(IconName::Copy)
                                                                    .size(px(13.))
                                                                    .text_color(p.fg_muted),
                                                            ),
                                                    ),
                                            )
                                            .when(r.source_kind == ResourceSourceKind::Include && !r.is_local, |el| {
                                                el.child(self.replacement_control(r, p, cx))
                                            })
                                            // Primary Single-Resource Update Button
                                            .child(
                                                h_flex()
                                                    .id("insp-update-one")
                                                    .test_support()
                                                    .when(editing_link, |el| el.hidden())
                                                    .w_full()
                                                    .py_2()
                                                    .rounded_lg()
                                                    .justify_center()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.accent_fg)
                                                    .cursor_pointer()
                                                    .when(
                                                        matches!(
                                                            st,
                                                            ResourceSyncState::Failed { .. }
                                                        ),
                                                        |el| {
                                                            el.bg(p.danger).hover(move |s| {
                                                                s.bg(p.danger.opacity(0.88))
                                                            })
                                                        },
                                                    )
                                                    .when(
                                                        !matches!(
                                                            st,
                                                            ResourceSyncState::Failed { .. }
                                                        ),
                                                        |el| {
                                                            el.bg(p.primary_bg())
                                                                .shadow(p.accent_shadows())
                                                                .hover(move |s| {
                                                                    s.bg(p.primary_bg_hover())
                                                                })
                                                        },
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.refresh_single_resource(
                                                            rid_update.clone(),
                                                            cx,
                                                        );
                                                    }))
                                                    .when(is_updating, |el| {
                                                        el.child(spinning_icon(
                                                            "insp-btn-spin",
                                                            px(13.),
                                                            p.accent_fg,
                                                        ))
                                                    })
                                                    .when(!is_updating, |el| {
                                                        el.child(
                                                            Icon::new(IconName::RefreshCw)
                                                                .size(px(13.))
                                                                .text_color(p.accent_fg),
                                                        )
                                                    })
                                                    .child(primary_btn_label),
                                            )
                                            // Local / Cached File Open Actions (Finder + Editor)
                                            .when(r.local_file_path.is_some(), |el| {
                                                el.child(
                                                    h_flex()
                                                        .w_full()
                                                        .gap_2()
                                                        .child(
                                                            h_flex()
                                                                .id("insp-open-finder")
                                                                .test_support()
                                                                .flex_1()
                                                                .py_1p5()
                                                                .rounded_lg()
                                                                .border_1()
                                                                .border_color(p.border_strong)
                                                                .bg(p.surface)
                                                                .justify_center()
                                                                .items_center()
                                                                .gap_1p5()
                                                                .text_xs()
                                                                .text_color(p.fg)
                                                                .cursor_pointer()
                                                                .hover(move |s| {
                                                                    s.bg(p.surface_hover)
                                                                        .border_color(p.accent)
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.reveal_resource_file(
                                                                            &rid_finder, cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    Icon::new(IconName::FolderOpen)
                                                                        .size(px(12.))
                                                                        .text_color(p.fg_muted),
                                                                )
                                                                .child(format!(
                                                                    "{}显示",
                                                                    crate::platform::file_manager_name()
                                                                )),
                                                        )
                                                        .child(
                                                            h_flex()
                                                                .id("insp-open-editor")
                                                                .test_support()
                                                                .flex_1()
                                                                .py_1p5()
                                                                .rounded_lg()
                                                                .border_1()
                                                                .border_color(p.border_strong)
                                                                .bg(p.surface)
                                                                .justify_center()
                                                                .items_center()
                                                                .gap_1p5()
                                                                .text_xs()
                                                                .text_color(p.fg)
                                                                .cursor_pointer()
                                                                .hover(move |s| {
                                                                    s.bg(p.surface_hover)
                                                                        .border_color(p.accent)
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.open_resource_file(
                                                                            &rid_editor, cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    Icon::new(
                                                                        IconName::ExternalLink,
                                                                    )
                                                                    .size(px(12.))
                                                                    .text_color(p.fg_muted),
                                                                )
                                                                .child("编辑器打开"),
                                                        ),
                                                )
                                            }),
                                    )
                                    // Section 2: Business Associations (Policy Groups & Route Navigation)
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .pt_2()
                                            .border_t_1()
                                            .border_color(p.border)
                                            .gap_1p5()
                                            .child(
                                                h_flex()
                                                    .justify_between()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(p.fg_secondary)
                                                            .child(if r.is_proxy_source() {
                                                                "引用策略组"
                                                            } else {
                                                                "绑定策略与路由联动"
                                                            }),
                                                    )
                                                    .when_some(r.rule_order, |el, ord| {
                                                        el.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(p.fg_muted)
                                                                .child(format!("规则序 #{ord}")),
                                                        )
                                                    }),
                                            )
                                            .child(if policy_pills.is_empty() {
                                                div()
                                                    .text_xs()
                                                    .text_color(p.fg_muted)
                                                    .child("当前配置未直接关联到策略组")
                                                    .into_any_element()
                                            } else {
                                                h_flex()
                                                    .flex_wrap()
                                                    .gap_1p5()
                                                    .children(policy_pills)
                                                    .into_any_element()
                                            })
                                            .when(!r.rule_flags.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(p.fg_muted)
                                                        .child(format!("规则参数：{}", r.rule_flags)),
                                                )
                                            })
                                            .when(!r.is_proxy_source(), |el| {
                                                let pol_route = first_policy.clone();
                                                let pol_grp = first_policy.clone();
                                                let title_r = r.title.clone();
                                                let title_d = r.title.clone();
                                                el.child(
                                                    h_flex()
                                                        .flex_wrap()
                                                        .gap_1p5()
                                                        .when_some(pol_route, |e, pol| {
                                                            e.child(
                                                                h_flex()
                                                                    .id("insp-jump-routes")
                                                                    .test_support()
                                                                    .px_2()
                                                                    .py_1()
                                                                    .rounded_lg()
                                                                    .border_1()
                                                                    .border_color(p.border_strong)
                                                                    .bg(p.surface_subtle)
                                                                    .items_center()
                                                                    .gap_1()
                                                                    .text_xs()
                                                                    .text_color(p.fg)
                                                                    .cursor_pointer()
                                                                    .hover(move |s| {
                                                                        s.bg(p.surface_hover)
                                                                            .border_color(p.accent)
                                                                    })
                                                                    .on_click(cx.listener(
                                                                        move |this, _, window, cx| {
                                                                            this.jump_to_routes_for_policy(
                                                                                pol.clone(),
                                                                                title_r.clone(),
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ))
                                                                    .child(
                                                                        Icon::new(IconName::Network)
                                                                            .size(px(11.))
                                                                            .text_color(p.accent),
                                                                    )
                                                                    .child("路由定位"),
                                                            )
                                                        })
                                                        .when_some(
                                                            if is_first_policy_builtin {
                                                                None
                                                            } else {
                                                                pol_grp
                                                            },
                                                            |e, pol| {
                                                                e.child(
                                                                    h_flex()
                                                                        .id("insp-jump-group")
                                                                        .test_support()
                                                                        .px_2()
                                                                        .py_1()
                                                                        .rounded_lg()
                                                                        .border_1()
                                                                        .border_color(
                                                                            p.border_strong,
                                                                        )
                                                                        .bg(p.surface_subtle)
                                                                        .items_center()
                                                                        .gap_1()
                                                                        .text_xs()
                                                                        .text_color(p.fg)
                                                                        .cursor_pointer()
                                                                        .hover(move |s| {
                                                                            s.bg(p.surface_hover)
                                                                                .border_color(
                                                                                    p.accent,
                                                                                )
                                                                        })
                                                                        .on_click(cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                this.jump_to_policy_group(
                                                                                    pol.clone(),
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        ))
                                                                        .child(
                                                                            Icon::new(
                                                                                IconName::LayoutDashboard,
                                                                            )
                                                                            .size(px(11.))
                                                                            .text_color(p.violet),
                                                                        )
                                                                        .child("策略组"),
                                                                )
                                                            },
                                                        )
                                                        .when_some(sample_domain, |e, dom| {
                                                            e.child(
                                                                h_flex()
                                                                    .id("insp-diag-sample")
                                                                    .test_support()
                                                                    .px_2()
                                                                    .py_1()
                                                                    .rounded_lg()
                                                                    .border_1()
                                                                    .border_color(p.border_strong)
                                                                    .bg(p.surface_subtle)
                                                                    .items_center()
                                                                    .gap_1()
                                                                    .text_xs()
                                                                    .text_color(p.fg)
                                                                    .cursor_pointer()
                                                                    .hover(move |s| {
                                                                        s.bg(p.surface_hover)
                                                                            .border_color(p.teal)
                                                                    })
                                                                    .on_click(cx.listener(
                                                                        move |this, _, window, cx| {
                                                                            this.jump_diagnose_sample(
                                                                                dom.clone(),
                                                                                title_d.clone(),
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ))
                                                                    .child(
                                                                        Icon::new(
                                                                            IconName::Inspector,
                                                                        )
                                                                        .size(px(11.))
                                                                        .text_color(p.teal),
                                                                    )
                                                                    .child("诊断示例"),
                                                            )
                                                        }),
                                                )
                                            }),
                                    )
                                    // Section 3: Nodes or Rules Content Preview
                                    .child(preview_section)
                                    // Section 4: Sync Metadata Footer
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .pt_2p5()
                                            .border_t_1()
                                            .border_color(p.border)
                                            .gap_1()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .child(format!(
                                                "上次更新：{} ({})",
                                                r.updated_at_full,
                                                r.relative_updated_label(now_ts)
                                            ))
                                            .when_some(r.file_size_bytes, |el, sz| {
                                                el.child(format!("文件体积：{}", format_bytes(sz)))
                                            })
                                            .when_some(r.from_module.clone(), |el, m| {
                                                el.child(format!("来源模块：{m}"))
                                            }),
                                    ),
                            ),
                    ),
            ))
    }

    fn render_inspector_preview_section(
        &self,
        p: Palette,
        r: &ExternalResource,
        preview: Option<&Result<ResourceContentPreview, String>>,
        mono: &SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if r.is_proxy_source() {
            let node_count = r.nodes.len();
            let first_group = r.bound_policies.first().cloned();
            let is_structured = self.subs.preview_tab == InspectorPreviewTab::Structured;

            let header = h_flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.fg_secondary)
                        .child(format!("可用节点预览 ({node_count})")),
                )
                .child(
                    h_flex()
                        .p_0p5()
                        .rounded_md()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .gap_0p5()
                        .child(
                            div()
                                .id("insp-tab-nodes")
                                .test_support()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .cursor_pointer()
                                .when(is_structured, |el| {
                                    el.bg(p.surface)
                                        .text_color(p.fg)
                                        .font_weight(FontWeight::MEDIUM)
                                })
                                .when(!is_structured, |el| el.text_color(p.fg_muted))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.subs.preview_tab = InspectorPreviewTab::Structured;
                                    cx.notify();
                                }))
                                .child("节点"),
                        )
                        .child(
                            div()
                                .id("insp-tab-raw")
                                .test_support()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .cursor_pointer()
                                .when(!is_structured, |el| {
                                    el.bg(p.surface)
                                        .text_color(p.fg)
                                        .font_weight(FontWeight::MEDIUM)
                                })
                                .when(is_structured, |el| el.text_color(p.fg_muted))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.subs.preview_tab = InspectorPreviewTab::RawFile;
                                    if let Some(sel) = this.current_selected_resource().cloned() {
                                        this.subs.ensure_preview_loaded(&sel);
                                    }
                                    cx.notify();
                                }))
                                .child("文件"),
                        ),
                );

            let body: AnyElement = if is_structured {
                if r.nodes.is_empty() {
                    div()
                        .w_full()
                        .p_3()
                        .rounded_lg()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .text_xs()
                        .text_color(p.fg_muted)
                        .child("未从本地缓存解析到节点，可前往策略组查看或点击上方更新")
                        .into_any_element()
                } else {
                    let limit = if self.subs.show_all_nodes { 120 } else { 8 };
                    let node_rows: Vec<AnyElement> = r
                        .nodes
                        .iter()
                        .take(limit)
                        .enumerate()
                        .map(|(i, n)| {
                            let is_active = !n.active_in_groups.is_empty();
                            h_flex()
                                .w_full()
                                .px_2p5()
                                .py_1p5()
                                .justify_between()
                                .items_center()
                                .gap_2()
                                .when(i > 0, |el| el.border_t_1().border_color(p.border))
                                .when(is_active, |el| el.bg(p.success.opacity(0.08)))
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap_1p5()
                                        .when(is_active, |el| {
                                            el.child(color_dot(p.success, px(5.)))
                                        })
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(if is_active {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if is_active {
                                                    p.success
                                                } else {
                                                    p.fg
                                                })
                                                .truncate()
                                                .child(n.name.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_md()
                                        .bg(p.surface)
                                        .border_1()
                                        .border_color(p.border)
                                        .text_xs()
                                        .text_color(p.fg_muted)
                                        .flex_shrink_0()
                                        .child(n.protocol.clone()),
                                )
                                .into_any_element()
                        })
                        .collect();

                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(
                            v_flex()
                                .w_full()
                                .rounded_lg()
                                .bg(p.surface_subtle)
                                .border_1()
                                .border_color(p.border)
                                .overflow_hidden()
                                .children(node_rows),
                        )
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .when(node_count > 8, |el| {
                                    el.child(
                                        div()
                                            .id("insp-toggle-all-nodes")
                                            .test_support()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.accent)
                                            .cursor_pointer()
                                            .hover(move |s| s.text_color(p.accent_hover))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.subs.show_all_nodes =
                                                    !this.subs.show_all_nodes;
                                                cx.notify();
                                            }))
                                            .child(if self.subs.show_all_nodes {
                                                "收起节点列表".to_string()
                                            } else {
                                                format!("查看全部 {node_count} 个节点")
                                            }),
                                    )
                                })
                                .when_some(first_group, |el, gid| {
                                    el.child(
                                        div()
                                            .id("insp-nodes-go-group")
                                            .test_support()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .cursor_pointer()
                                            .hover(move |s| s.text_color(p.accent))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.jump_to_policy_group(gid.clone(), cx);
                                            }))
                                            .child("前往策略组测速 →"),
                                    )
                                }),
                        )
                        .into_any_element()
                }
            } else {
                self.render_code_preview_box(p, preview, mono, cx)
            };

            return v_flex()
                .w_full()
                .pt_2p5()
                .border_t_1()
                .border_color(p.border)
                .gap_2()
                .child(header)
                .child(body)
                .into_any_element();
        }

        // RuleSet content preview
        let rule_cnt_str = r
            .item_count
            .map(|n| format!("{} 条", format_compact_count(n)))
            .unwrap_or_else(|| "缓存预览".to_string());

        let breakdown_chips: Vec<AnyElement> = preview
            .and_then(|res| res.as_ref().ok())
            .map(|pr| {
                pr.type_breakdown
                    .iter()
                    .map(|(k, v)| {
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .bg(p.surface_subtle)
                            .border_1()
                            .border_color(p.border)
                            .text_xs()
                            .text_color(p.fg_secondary)
                            .child(format!("{k} {}", format_compact_count(*v)))
                            .into_any_element()
                    })
                    .collect()
            })
            .unwrap_or_default();

        v_flex()
            .w_full()
            .pt_2p5()
            .border_t_1()
            .border_color(p.border)
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg_secondary)
                            .child(format!("规则内容预览 ({rule_cnt_str})")),
                    )
                    .when(r.hit_count > 0, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.accent)
                                .child(format!("{} 次命中", r.hit_count)),
                        )
                    }),
            )
            .when(!breakdown_chips.is_empty(), |el| {
                el.child(h_flex().flex_wrap().gap_1().children(breakdown_chips))
            })
            .child(self.render_code_preview_box(p, preview, mono, cx))
            .into_any_element()
    }

    fn render_code_preview_box(
        &self,
        p: Palette,
        preview: Option<&Result<ResourceContentPreview, String>>,
        mono: &SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match preview {
            Some(Ok(pr)) => {
                let rows: Vec<AnyElement> = pr
                    .preview_lines
                    .iter()
                    .enumerate()
                    .map(|(idx, line)| {
                        let trimmed = line.trim_start();
                        let col = if trimmed.starts_with('#') || trimmed.starts_with("//") {
                            p.fg_muted
                        } else if trimmed.starts_with('[') {
                            p.accent
                        } else {
                            p.fg_secondary
                        };
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(22.))
                                    .flex_shrink_0()
                                    .text_right()
                                    .text_color(p.fg_muted.opacity(0.5))
                                    .child(format!("{}", idx + 1)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(col)
                                    .child(line.clone()),
                            )
                            .into_any_element()
                    })
                    .collect();

                let has_more = pr.total_lines > pr.preview_lines.len();
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .id("insp-code-scroll")
                            .w_full()
                            .max_h(if self.subs.preview_expanded {
                                px(380.)
                            } else {
                                px(196.)
                            })
                            .rounded_lg()
                            .bg(p.canvas)
                            .border_1()
                            .border_color(p.border)
                            .overflow_y_scrollbar()
                            .child(
                                v_flex()
                                    .w_full()
                                    .flex_shrink_0()
                                    .p_2()
                                    .gap_0p5()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .children(rows),
                            ),
                    )
                    .when(has_more || self.subs.preview_expanded, |el| {
                        el.child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(div().text_xs().text_color(p.fg_muted).child(format!(
                                    "显示前 {} / {} 行",
                                    pr.preview_lines.len(),
                                    pr.total_lines
                                )))
                                .child(
                                    div()
                                        .id("insp-toggle-preview-more")
                                        .test_support()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.accent)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.subs.preview_expanded =
                                                !this.subs.preview_expanded;
                                            if let Some(sel) =
                                                this.current_selected_resource().cloned()
                                            {
                                                this.subs.ensure_preview_loaded(&sel);
                                            }
                                            cx.notify();
                                        }))
                                        .child(if self.subs.preview_expanded {
                                            "收起"
                                        } else {
                                            "展开更多"
                                        }),
                                ),
                        )
                    })
                    .into_any_element()
            }
            Some(Err(err)) => div()
                .w_full()
                .p_3()
                .rounded_lg()
                .bg(p.surface_subtle)
                .border_1()
                .border_color(p.border)
                .text_xs()
                .text_color(p.fg_muted)
                .child(err.clone())
                .into_any_element(),
            None => div()
                .w_full()
                .p_3()
                .rounded_lg()
                .bg(p.surface_subtle)
                .border_1()
                .border_color(p.border)
                .text_xs()
                .text_color(p.fg_muted)
                .child("选择资源后自动加载预览")
                .into_any_element(),
        }
    }
}
