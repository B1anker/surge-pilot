use super::style::*;
use super::*;

impl SurgePilotApp {
    pub(super) fn toggle_inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.routes.inspector_open {
            self.set_inspector_open(false, cx);
        } else {
            self.set_inspector_open(true, cx);
            self.routes.inspector_seq = self.routes.inspector_seq.wrapping_add(1);
            if self.routes.inspector_mode.is_none() {
                if let Some(first) = self.workspace.rules.first().cloned() {
                    self.select_rule_for_inspector(first.id, window, cx);
                    return;
                }
            }
            cx.notify();
        }
    }

    // -------------------------------------------------------------------------
    // Floating Bottom Draft / Publish Bar (Designs 1 & 2!)
    // -------------------------------------------------------------------------
    pub(super) fn render_floating_draft_bar(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.active_view == ActiveView::Dns && self.dns.has_draft() {
            let count = self.dns.draft_diff_count().max(1);
            let right_inset = if self.dns.drawer_open {
                px(368.)
            } else {
                px(0.)
            };
            return Some(
                div()
                    .id("floating-host-draft-anchor")
                    .absolute()
                    .bottom(px(18.))
                    .left_0()
                    .flex()
                    .justify_center()
                    .px_6()
                    .child(animated_floating_bar(
                        "floating-host-draft-bar",
                        h_flex()
                            .id("floating-host-draft-pill")
                            .test_support()
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .px_4()
                            .py_2p5()
                            .rounded_2xl()
                            .bg(p.floating_bg)
                            .border_1()
                            .border_color(p.floating_border)
                            .shadow(p.floating_shadows())
                            .items_center()
                            .gap_4()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .when(self.busy, |el| {
                                        el.child(spinning_icon("host-pub-spin", px(13.5), p.accent))
                                    })
                                    .when(!self.busy, |el| {
                                        el.child(breathing_dot("host-draft-dot", px(6.5), p.warning))
                                    })
                                    .child(
                                        v_flex()
                                            .gap(px(1.))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child(if self.busy {
                                                        "正在备份并发布 Host 到 Surge…".to_string()
                                                    } else {
                                                        format!("{count} 处本地 Host 草稿待发布")
                                                    }),
                                            )
                                            .when(!self.busy, |el| {
                                                el.child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(p.fg_muted)
                                                        .child(if Self::services(cx).capabilities.is_mihomo {
                                                            "将自动备份原配置并通过 mihomo API 校验重载"
                                                        } else {
                                                            "将自动备份原配置并通过 surge-cli 校验重载"
                                                        }),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .when(!self.busy, |el| {
                                        el.child(
                                            div()
                                                .id("host-draft-discard")
                                                .test_support()
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded_lg()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg_muted)
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(p.danger.opacity(0.10))
                                                        .text_color(p.danger)
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.host_discard_draft(cx);
                                                }))
                                                .child("放弃"),
                                        )
                                        .child(
                                            h_flex()
                                                .id("host-draft-publish")
                                                .test_support()
                                                .px_3p5()
                                                .py_1p5()
                                                .rounded_lg()
                                                .bg(p.primary_bg())
                                                .text_color(p.accent_fg)
                                                .shadow(p.accent_shadows())
                                                .items_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .hover(move |s| s.bg(p.primary_bg_hover()))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.host_publish_draft(cx);
                                                }))
                                                .child("发布 Host")
                                                .child(
                                                    div()
                                                        .px_1()
                                                        .py(px(0.5))
                                                        .rounded(px(4.))
                                                        .bg(hsla(0., 0., 1., 0.18))
                                                        .text_size(px(10.))
                                                        .text_color(p.accent_fg)
                                                        .child("⌘S"),
                                                ),
                                        )
                                    }),
                            ),
                    ))
                    .with_spring(
                        "floating-host-bar-right-spring",
                        SpringAnimation::new(SpringConfig::new(420.0, 34.0, 1.0))
                            .with_epsilon(0.5)
                            .to(right_inset),
                        |el, r| el.right(r),
                    )
                    .into_any_element(),
            );
        }

        if self.active_view == ActiveView::TrafficCapture
            && self.capture.phase == state::CapturePhase::Done
        {
            return None;
        }

        let pending = self.pending_changes();
        if pending.is_empty() && !self.busy {
            return None;
        }
        let total = pending.len();
        let mut added = 0usize;
        let mut modified = 0usize;
        let mut removed = 0usize;
        for item in pending {
            match item {
                ChangeItem::Added { .. } => added += 1,
                ChangeItem::Removed { .. } => removed += 1,
                ChangeItem::Modified { .. }
                | ChangeItem::Toggled { .. }
                | ChangeItem::Updated { .. } => modified += 1,
            }
        }
        let mut parts = Vec::new();
        if added > 0 {
            parts.push(format!("+{added} 新增"));
        }
        if modified > 0 {
            parts.push(format!("~{modified} 修改"));
        }
        if removed > 0 {
            parts.push(format!("-{removed} 移除"));
        }
        let breakdown = parts.join(" · ");
        let is_draft_only = self.workspace.is_draft_mode;

        let on_changes_view = self.active_view == ActiveView::ChangesAndBackups;
        let right_inset = if self.active_view == ActiveView::Routes && self.routes.inspector_open {
            px(332.)
        } else {
            px(0.)
        };

        Some(
            div()
                .absolute()
                .bottom(px(18.))
                .left_0()
                .flex()
                .justify_center()
                .px_6()
                .child(animated_floating_bar(
                    SharedString::from(format!("floating-draft-{}", self.floating_bar_seq)),
                    h_flex()
                        .id("floating-draft-bar")
                        .test_support()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .px_3p5()
                        .py_2()
                        .rounded_2xl()
                        .bg(p.floating_bg)
                        .border_1()
                        .border_color(p.floating_border)
                        .shadow(p.floating_shadows())
                        .items_center()
                        .gap_4()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .when(self.busy, |el| {
                                    el.child(spinning_icon("draft-busy-spin", px(14.), p.accent))
                                })
                                .when(!self.busy, |el| {
                                    el.child(breathing_dot("draft-dot", px(6.5), p.warning))
                                })
                                .child(
                                    v_flex()
                                        .gap(px(1.))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child(if self.busy {
                                                    format!(
                                                        "正在备份并发布到 {}…",
                                                        Self::services(cx).capabilities.backend_name
                                                    )
                                                } else if is_draft_only {
                                                    format!("{total} 处草稿待保存")
                                                } else {
                                                    format!("{total} 处待发布变更")
                                                }),
                                        )
                                        .when(!breakdown.is_empty() && !self.busy, |el| {
                                            el.child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.fg_muted)
                                                    .child(breakdown),
                                            )
                                        }),
                                ),
                        )
                        .child(h_flex().items_center().gap_1p5().when(!self.busy, |el| {
                            el.when(!on_changes_view, |el| {
                                el.child(
                                    div()
                                        .id("draft-review")
                                        .test_support()
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface_subtle)
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.fg_secondary)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.switch_view(ActiveView::ChangesAndBackups, cx);
                                        }))
                                        .child("查看 Diff"),
                                )
                            })
                            .child(
                                div()
                                    .id("draft-discard")
                                    .test_support()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded_lg()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_muted)
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(p.danger.opacity(0.10)).text_color(p.danger)
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.discard_staged_changes(window, cx);
                                    }))
                                    .child("放弃"),
                            )
                            .child(
                                h_flex()
                                    .id("draft-publish")
                                    .test_support()
                                    .px_3p5()
                                    .py_1p5()
                                    .rounded_lg()
                                    .bg(p.primary_bg())
                                    .text_color(p.accent_fg)
                                    .shadow(p.accent_shadows())
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.primary_bg_hover()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.publish_staged_changes(cx);
                                    }))
                                    .child(if is_draft_only {
                                        "保存草稿"
                                    } else {
                                        "发布变更"
                                    })
                                    .child(
                                        div()
                                            .px_1()
                                            .py(px(0.5))
                                            .rounded(px(4.))
                                            .bg(hsla(0., 0., 1., 0.18))
                                            .text_size(px(10.))
                                            .text_color(p.accent_fg)
                                            .child("⌘S"),
                                    ),
                            )
                        })),
                ))
                .with_spring(
                    "floating-bar-right-spring",
                    SpringAnimation::new(SpringConfig::new(420.0, 34.0, 1.0))
                        .with_epsilon(0.5)
                        .to(right_inset),
                    |el, r| el.right(r),
                )
                .into_any_element(),
        )
    }

    // -------------------------------------------------------------------------
    // Top-Center Toast Notification (Never collides with Search Bar or Inspector)
    // -------------------------------------------------------------------------
    pub(super) fn render_toast(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.toast_visible {
            return None;
        }
        let col = if self.status_is_error {
            p.danger
        } else {
            p.success
        };
        let icon = if self.status_is_error {
            IconName::CircleAlert
        } else {
            IconName::CircleCheck
        };
        Some(
            div()
                .absolute()
                .top(px(60.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px_6()
                .child(animated_toast(
                    SharedString::from(format!("toast-{}", self.toast_seq)),
                    h_flex()
                        .id("toast-pill")
                        .test_support()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .max_w(px(480.))
                        .px_3p5()
                        .py_2()
                        .rounded_full()
                        .bg(p.floating_bg)
                        .border_1()
                        .border_color(col.opacity(0.38))
                        .shadow(p.floating_shadows())
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toast_visible = false;
                            cx.notify();
                        }))
                        .child(Icon::new(icon).size(px(14.)).text_color(col))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.fg)
                                .truncate()
                                .child(self.status_message.clone()),
                        )
                        .child(
                            Icon::new(IconName::Close)
                                .size(px(11.))
                                .text_color(p.fg_muted),
                        ),
                ))
                .into_any_element(),
        )
    }

    pub(super) fn render_readonly_banner(&self, p: Palette) -> Option<AnyElement> {
        let err = self.workspace.error.as_ref()?;
        Some(
            h_flex()
                .w_full()
                .flex_shrink_0()
                .px_4()
                .py_2()
                .bg(p.danger.opacity(0.10))
                .border_b_1()
                .border_color(p.danger.opacity(0.24))
                .items_center()
                .gap_2()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size(px(13.))
                        .text_color(p.danger),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.danger)
                        .child(err.clone()),
                )
                .into_any_element(),
        )
    }
}
