use super::capture::format_capture_duration;
use super::state::CapturePhase;
use super::style::*;
use super::*;

impl SurgePilotApp {
    pub(super) fn render_sidebar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let active_rule_count = self.workspace.rules.iter().filter(|r| r.enabled).count();
        let total_rule_count = self.workspace.rules.len();
        let pending_count = self.pending_changes().len();
        let capture_recording = self.capture.phase == CapturePhase::Recording;
        let capture_badge = if capture_recording {
            Some(format_capture_duration(self.capture.elapsed_secs))
        } else if self.capture.phase == CapturePhase::Done {
            let cnt = self.capture_current_domains().len();
            (cnt > 0).then(|| cnt.to_string())
        } else {
            None
        };

        let nav_groups: [(
            &str,
            &[(ActiveView, &str, &str, IconName, &str, Option<String>, bool)],
        ); 3] = [
            (
                "路由与网络",
                &[
                    (
                        ActiveView::Routes,
                        "nav-routes",
                        "路由规则",
                        IconName::Network,
                        "⌘1",
                        Some(total_rule_count.to_string()),
                        false,
                    ),
                    (
                        ActiveView::LiveTraffic,
                        "nav-traffic",
                        "实时流量",
                        IconName::Globe,
                        "⌘2",
                        if self.traffic.live.is_empty() {
                            None
                        } else {
                            Some(self.traffic.live.len().to_string())
                        },
                        false,
                    ),
                    (
                        ActiveView::TrafficCapture,
                        "nav-capture",
                        "流量捕获",
                        IconName::Eye,
                        "⌘3",
                        capture_badge,
                        capture_recording,
                    ),
                    (
                        ActiveView::Dns,
                        "nav-dns",
                        "DNS & Host",
                        IconName::HardDrive,
                        "⌘4",
                        None,
                        false,
                    ),
                ],
            ),
            (
                "策略与诊断",
                &[
                    (
                        ActiveView::Groups,
                        "nav-groups",
                        "策略组",
                        IconName::LayoutDashboard,
                        "⌘5",
                        Some(self.workspace.groups.len().to_string()),
                        false,
                    ),
                    (
                        ActiveView::Diagnostics,
                        "nav-diag",
                        "路由诊断",
                        IconName::Inspector,
                        "⌘6",
                        None,
                        false,
                    ),
                    (
                        ActiveView::Subscriptions,
                        "nav-subs",
                        "订阅与规则集",
                        IconName::RefreshCw,
                        "⌘7",
                        if self.external_resources.is_empty() {
                            None
                        } else {
                            Some(self.external_resources.len().to_string())
                        },
                        false,
                    ),
                ],
            ),
            (
                "配置与版本",
                &[
                    (
                        ActiveView::ChangesAndBackups,
                        "nav-changes",
                        "草稿与变更",
                        IconName::GalleryVerticalEnd,
                        "⌘8",
                        if pending_count > 0 {
                            Some(pending_count.to_string())
                        } else if !self.backups.is_empty() {
                            Some(self.backups.len().to_string())
                        } else {
                            None
                        },
                        pending_count > 0,
                    ),
                    (
                        ActiveView::FinalConfig,
                        "nav-final",
                        "最终配置",
                        IconName::FileText,
                        "⌘9",
                        None,
                        false,
                    ),
                ],
            ),
        ];

        // Exact Y offsets matching fixed section headers (22px), rows (32px),
        // row gap (2px), and section gap (14px) for smooth physical spring pill glide.
        let active_pill_y = match self.active_view {
            ActiveView::Routes => px(24.),
            ActiveView::LiveTraffic => px(58.),
            ActiveView::TrafficCapture => px(92.),
            ActiveView::Dns => px(126.),
            ActiveView::Groups => px(196.),
            ActiveView::Diagnostics => px(230.),
            ActiveView::Subscriptions => px(264.),
            ActiveView::ChangesAndBackups => px(334.),
            ActiveView::FinalConfig => px(368.),
        };

        let nav_sections: Vec<AnyElement> = nav_groups
            .into_iter()
            .map(|(section_title, items)| {
                let rows: Vec<_> = items
                    .iter()
                    .map(
                        |(view, id_str, title, icon_name, shortcut, badge, highlight_badge)| {
                            let view = *view;
                            let is_active = self.active_view == view;
                            let highlight_badge = *highlight_badge;
                            h_flex()
                                .id(*id_str)
                                .test_support()
                                .w_full()
                                .h(px(32.))
                                .px_2p5()
                                .rounded_lg()
                                .items_center()
                                .justify_between()
                                .relative()
                                .cursor_pointer()
                                .when(is_active, |el| {
                                    el.text_color(if p.is_dark { p.fg } else { p.accent })
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .when(!is_active, |el| {
                                    el.text_color(p.fg_secondary)
                                        .hover(move |s| {
                                            s.bg(if p.is_dark {
                                                p.surface_subtle.opacity(0.55)
                                            } else {
                                                hsla(220.0 / 360.0, 0.14, 0.14, 0.045)
                                            })
                                            .text_color(p.fg)
                                        })
                                        .active(move |s| s.bg(p.surface_active))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.switch_view(view, cx);
                                }))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(
                                            Icon::new(icon_name.clone()).size(px(14.5)).text_color(
                                                if is_active { p.accent } else { p.fg_muted },
                                            ),
                                        )
                                        .child(div().text_size(px(13.)).truncate().child(*title)),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .when_some(badge.clone(), |el, b| {
                                            el.child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .px_1p5()
                                                    .py(px(1.))
                                                    .rounded_full()
                                                    .font_weight(if highlight_badge || is_active {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::MEDIUM
                                                    })
                                                    .bg(if highlight_badge {
                                                        if view == ActiveView::TrafficCapture {
                                                            p.danger
                                                        } else {
                                                            p.accent
                                                        }
                                                    } else if is_active {
                                                        p.accent.opacity(if p.is_dark {
                                                            0.22
                                                        } else {
                                                            0.15
                                                        })
                                                    } else {
                                                        hsla(0., 0., 0., 0.)
                                                    })
                                                    .text_color(if highlight_badge {
                                                        p.accent_fg
                                                    } else if is_active {
                                                        p.accent
                                                    } else {
                                                        p.fg_muted
                                                    })
                                                    .child(b),
                                            )
                                        })
                                        .when(!highlight_badge, |el| {
                                            el.child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(p.fg_muted.opacity(0.65))
                                                    .child(*shortcut),
                                            )
                                        }),
                                )
                        },
                    )
                    .collect();

                v_flex()
                    .gap(px(2.))
                    .child(
                        div()
                            .h(px(22.))
                            .px_2p5()
                            .flex()
                            .items_center()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg_muted.opacity(0.8))
                            .child(section_title),
                    )
                    .children(rows)
                    .into_any_element()
            })
            .collect();

        let (mode_label, mode_color) = if self.workspace.error.is_some() {
            ("只读模式", p.danger)
        } else if self.workspace.is_draft_mode {
            ("仅草稿", p.warning)
        } else if self.busy {
            ("发布中…", p.accent)
        } else if pending_count > 0 {
            ("有待发布变更", p.warning)
        } else if self.workspace.detached() {
            ("已连接 · 独立规则", p.success)
        } else {
            ("已连接 · 正式模式", p.success)
        };

        let profile_name = if self.workspace.active_profile_name.is_empty() {
            "未检测到配置".to_string()
        } else {
            self.workspace.active_profile_name.clone()
        };
        let mono = cx.theme().mono_font_family.clone();

        v_flex()
            .w(px(224.))
            .h_full()
            .flex_shrink_0()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.border)
            .justify_between()
            .child(
                v_flex()
                    .w_full()
                    // Native traffic-light drag strip (macOS only; Windows has a native title bar
                    // and HTCAPTION hit-testing prevents clicks on client content inside the area).
                    .child(
                        div()
                            .w_full()
                            .h(px(40.))
                            .flex_shrink_0()
                            .when(cfg!(target_os = "macos"), |el| {
                                el.window_control_area(WindowControlArea::Drag)
                            }),
                    )
                    // Brand header + Active Profile chip + Navigation
                    .child(
                        v_flex()
                            .px_3()
                            .gap_3p5()
                            // Clean borderless brand block (Designs 1 & 3)
                            .child(
                                h_flex()
                                    .px_1()
                                    .items_center()
                                    .gap_2p5()
                                    .when(cfg!(target_os = "macos"), |el| {
                                        el.window_control_area(WindowControlArea::Drag)
                                    })
                                    .child(
                                        img(self.app_icon.clone())
                                            .w(px(28.))
                                            .h(px(28.))
                                            .rounded_lg()
                                            .flex_shrink_0(),
                                    )
                                    .child(
                                        v_flex()
                                            .gap(px(1.))
                                            .min_w_0()
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(p.fg)
                                                            .child("Surge Pilot"),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .id("sb-version-update-btn")
                                                            .test_support()
                                                            .items_center()
                                                            .gap_1()
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_md()
                                                            .cursor_pointer()
                                                            .hover(move |s| s.bg(p.accent_soft))
                                                            .on_click(cx.listener(|this, _, window, cx| {
                                                                this.open_app_update_modal(window, cx);
                                                            }))
                                                            .child({
                                                                let has_update = self
                                                                    .app_update_modal
                                                                    .read(cx)
                                                                    .has_update();
                                                                div()
                                                                    .text_size(px(10.))
                                                                    .text_color(if has_update {
                                                                        p.accent
                                                                    } else {
                                                                        p.fg_muted
                                                                    })
                                                                    .child(if has_update {
                                                                        format!("v{APP_VERSION} 可更新")
                                                                    } else {
                                                                        format!("v{APP_VERSION}")
                                                                    })
                                                            })
                                                            .when(
                                                                self.app_update_modal
                                                                    .read(cx)
                                                                    .has_update(),
                                                                |el| {
                                                                    el.child(
                                                                        div()
                                                                            .w(px(5.))
                                                                            .h(px(5.))
                                                                            .rounded_full()
                                                                            .bg(p.accent),
                                                                    )
                                                                },
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .when(self.busy, |el| {
                                                        el.child(spinning_icon(
                                                            "sb-busy-spin",
                                                            px(10.),
                                                            mode_color,
                                                        ))
                                                    })
                                                    .when(!self.busy, |el| {
                                                        el.child(breathing_dot(
                                                            "sb-mode-dot",
                                                            px(5.),
                                                            mode_color,
                                                        ))
                                                    })
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(mode_color)
                                                            .truncate()
                                                            .child(mode_label),
                                                    ),
                                            ),
                                    ),
                            )
                            // Active Profile Chip (Design 2)
                            .child(
                                h_flex()
                                    .w_full()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded_lg()
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.border)
                                    .justify_between()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .min_w_0()
                                            .child(color_dot(
                                                if self.workspace.error.is_some() {
                                                    p.danger
                                                } else if self.workspace.is_draft_mode {
                                                    p.warning
                                                } else {
                                                    p.success
                                                },
                                                px(6.),
                                            ))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.fg)
                                                    .truncate()
                                                    .child(profile_name),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(p.surface_subtle)
                                            .text_color(p.fg_muted)
                                            .flex_shrink_0()
                                            .child(if self.workspace.detached() {
                                                "独立"
                                            } else if self.workspace.is_draft_mode {
                                                "草稿"
                                            } else {
                                                "内联"
                                            }),
                                    ),
                            )
                            // Grouped navigation with smooth physical spring sliding pill
                            .child(
                                div()
                                    .w_full()
                                    .relative()
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(32.))
                                            .rounded_lg()
                                            .bg(if p.is_dark {
                                                p.surface_subtle
                                            } else {
                                                p.accent_soft
                                            })
                                            .border_1()
                                            .border_color(if p.is_dark {
                                                p.border_strong
                                            } else {
                                                p.accent.opacity(0.18)
                                            })
                                            .absolute()
                                            .left_0()
                                            .child(
                                                div()
                                                    .w(px(3.))
                                                    .h(px(16.))
                                                    .rounded_full()
                                                    .bg(p.accent)
                                                    .absolute()
                                                    .left(px(0.))
                                                    .top(px(7.)),
                                            )
                                            .with_spring(
                                                "sidebar-nav-spring-pill",
                                                SpringAnimation::new(SpringConfig::new(
                                                    420.0, 32.0, 1.0,
                                                ))
                                                .with_epsilon(0.5)
                                                .to(active_pill_y),
                                                |el, top| el.top(top),
                                            ),
                                    )
                                    .child(v_flex().gap(px(14.)).children(nav_sections)),
                            ),
                    ),
            )
            // Compact Connection & Theme Card (Designs 1 & 2)
            .child(
                v_flex().p_3().child(
                    v_flex()
                        .w_full()
                        .p_2p5()
                        .gap_1p5()
                        .rounded_xl()
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(if self.surge_cli_ready {
                                            breathing_dot("sb-cli-dot", px(5.), p.success)
                                                .into_any_element()
                                        } else {
                                            color_dot(p.fg_muted.opacity(0.5), px(5.5))
                                                .into_any_element()
                                        })
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg)
                                                .child(
                                                    if Self::services(cx).capabilities.is_mihomo {
                                                        if self.surge_cli_ready {
                                                            "mihomo API 已连接"
                                                        } else {
                                                            "mihomo 未连接"
                                                        }
                                                    } else if self.surge_cli_ready {
                                                        "Surge CLI 已连接"
                                                    } else {
                                                        "离线模式"
                                                    },
                                                ),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .id("sb-toggle-theme")
                                        .test_support()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(p.border)
                                        .bg(p.surface_subtle)
                                        .items_center()
                                        .gap_1()
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(p.fg_secondary)
                                        .hover(move |s| {
                                            s.bg(p.surface_hover)
                                                .text_color(p.fg)
                                                .border_color(p.border_strong)
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.toggle_theme(window, cx)
                                        }))
                                        .child(
                                            Icon::new(if self.is_dark {
                                                IconName::Sun
                                            } else {
                                                IconName::Moon
                                            })
                                            .size(px(11.5))
                                            .text_color(if self.is_dark {
                                                p.warning
                                            } else {
                                                p.accent
                                            }),
                                        )
                                        .child(if self.is_dark { "浅色" } else { "暗黑" }),
                                ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .child(div().text_size(px(11.)).text_color(p.fg_muted).child(
                                    if let Some(ref ts) = self.traffic.summary {
                                        format!(
                                            "↓ {} · ↑ {}",
                                            format_rate(ts.down_rate_bps),
                                            format_rate(ts.up_rate_bps)
                                        )
                                    } else {
                                        format!(
                                            "启用 {active_rule_count} / {total_rule_count} 条规则"
                                        )
                                    },
                                ))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.fg_muted)
                                        .child(format!("{active_rule_count}/{total_rule_count}")),
                                ),
                        )
                        .when_some(self.traffic.hourly.as_ref(), |el, ht| {
                            let total = ht.total_today_bytes();
                            let proxied = ht.total_proxied_bytes();
                            let direct = ht.total_direct_bytes();
                            let sum = proxied.saturating_add(direct).max(1);
                            let proxy_frac = (proxied as f32 / sum as f32).clamp(0.06, 0.94);
                            let dns_hint = self
                                .traffic.dns_latency
                                .as_ref()
                                .map(|d| format!("DNS {}ms", d.median_ms))
                                .unwrap_or_default();
                            el.when(total > 0, |inner| {
                                inner
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .h(px(3.5))
                                            .mt_0p5()
                                            .rounded_full()
                                            .bg(p.success.opacity(0.65))
                                            .overflow_hidden()
                                            .child(
                                                div().h_full().w(relative(proxy_frac)).bg(p.accent),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_size(px(10.))
                                                    .font_family(mono.clone())
                                                    .text_color(p.fg_muted)
                                                    .child(format!("今日 {}", format_bytes(total))),
                                            )
                                            .when(!dns_hint.is_empty(), |d_el| {
                                                d_el.child(
                                                    div()
                                                        .text_size(px(10.))
                                                        .font_family(mono.clone())
                                                        .text_color(p.fg_muted)
                                                        .child(dns_hint),
                                                )
                                            }),
                                    )
                            })
                        }),
                ),
            )
    }

    // -------------------------------------------------------------------------
    // Unified Single-Row Draggable Top Toolbar (Designs 1, 2 & 3)
    // -------------------------------------------------------------------------
}
