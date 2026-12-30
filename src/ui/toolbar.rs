use super::capture::format_capture_duration;
use super::state::CapturePhase;
use super::style::*;
use super::*;

impl SurgePilotApp {
    pub(super) fn render_toolbar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let undo_len = if self.active_view == ActiveView::Dns {
            self.dns.history.len()
        } else {
            self.workspace.history.len()
        };
        let raw_query = self.routes.search_input.read(cx).value().trim().to_string();
        let dns_query = self.dns.query.read(cx).value().trim().to_string();
        let subs_query = self.subs.query.read(cx).value().trim().to_string();
        let backups_query = self.backups_panel.query.read(cx).value().trim().to_string();

        let (crumb_parent, crumb_current) = match self.active_view {
            ActiveView::Routes => ("路由", "个人分流规则"),
            ActiveView::LiveTraffic => ("网络", "实时流量"),
            ActiveView::TrafficCapture => ("网络", "流量捕获"),
            ActiveView::Dns => ("网络", "DNS 与 Host"),
            ActiveView::Groups => ("策略", "策略组与测速"),
            ActiveView::Diagnostics => ("诊断", "路由命中查询"),
            ActiveView::Subscriptions => ("订阅", "机场与外部规则集"),
            ActiveView::ChangesAndBackups => ("版本", "草稿与配置备份"),
            ActiveView::FinalConfig => ("配置", "最终生效配置"),
        };

        let search_bar: AnyElement = match self.active_view {
            ActiveView::Routes => h_flex()
                .flex_1()
                .max_w(px(440.))
                .h(px(32.))
                .items_center()
                .gap_1p5()
                .pl_2p5()
                .pr_2()
                .rounded_lg()
                .border_1()
                .border_color(if !raw_query.is_empty() {
                    p.accent.opacity(0.6)
                } else {
                    p.border_strong
                })
                .bg(p.surface_subtle)
                .child(Icon::new(IconName::Search).size(px(13.5)).text_color(
                    if !raw_query.is_empty() {
                        p.accent
                    } else {
                        p.fg_muted
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.routes.search_input).appearance(false)),
                )
                .when(!raw_query.is_empty(), |el| {
                    el.child(
                        div()
                            .id("tb-clear-search")
                            .test_support()
                            .w(px(18.))
                            .h(px(18.))
                            .rounded_full()
                            .bg(p.surface_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(p.fg_muted)
                            .hover(move |s| s.text_color(p.fg).bg(p.border_strong))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.diag.loading_query = None;
                                this.routes.new_rule_type = RuleType::DomainSuffix;
                                this.routes.search_input
                                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Close).size(px(10.))),
                    )
                })
                .when(raw_query.is_empty(), |el| el.child(kbd_badge("⌘K", p)))
                .into_any_element(),
            ActiveView::Dns => h_flex()
                .flex_1()
                .max_w(px(440.))
                .h(px(32.))
                .items_center()
                .gap_1p5()
                .pl_2p5()
                .pr_2()
                .rounded_lg()
                .border_1()
                .border_color(if !dns_query.is_empty() {
                    p.accent.opacity(0.6)
                } else {
                    p.border_strong
                })
                .bg(p.surface_subtle)
                .child(Icon::new(IconName::Search).size(px(13.5)).text_color(
                    if !dns_query.is_empty() {
                        p.accent
                    } else {
                        p.fg_muted
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.dns.query).appearance(false)),
                )
                .when(!dns_query.is_empty(), |el| {
                    el.child(
                        div()
                            .id("tb-clear-dns-search")
                            .test_support()
                            .w(px(18.))
                            .h(px(18.))
                            .rounded_full()
                            .bg(p.surface_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(p.fg_muted)
                            .hover(move |s| s.text_color(p.fg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dns
                                    .query
                                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Close).size(px(10.))),
                    )
                })
                .when(dns_query.is_empty(), |el| el.child(kbd_badge("⌘K", p)))
                .into_any_element(),
            ActiveView::Subscriptions => h_flex()
                .flex_1()
                .max_w(px(400.))
                .h(px(30.))
                .items_center()
                .gap_1p5()
                .px_2p5()
                .rounded_lg()
                .border_1()
                .border_color(if !subs_query.is_empty() {
                    p.accent.opacity(0.6)
                } else {
                    p.border_strong
                })
                .bg(p.surface_subtle)
                .child(Icon::new(IconName::Search).size(px(13.5)).text_color(
                    if !subs_query.is_empty() {
                        p.accent
                    } else {
                        p.fg_muted
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.subs.query).appearance(false)),
                )
                .when(!subs_query.is_empty(), |el| {
                    el.child(
                        div()
                            .id("tb-clear-subs-search")
                            .test_support()
                            .w(px(18.))
                            .h(px(18.))
                            .rounded_full()
                            .bg(p.surface_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(p.fg_muted)
                            .hover(move |s| s.text_color(p.fg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.subs
                                    .query
                                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Close).size(px(10.))),
                    )
                })
                .when(subs_query.is_empty(), |el| el.child(kbd_badge("⌘K", p)))
                .into_any_element(),
            ActiveView::ChangesAndBackups => h_flex()
                .flex_1()
                .max_w(px(400.))
                .h(px(30.))
                .items_center()
                .gap_1p5()
                .px_2p5()
                .rounded_lg()
                .border_1()
                .border_color(if !backups_query.is_empty() {
                    p.accent.opacity(0.6)
                } else {
                    p.border_strong
                })
                .bg(p.surface_subtle)
                .child(Icon::new(IconName::Search).size(px(13.5)).text_color(
                    if !backups_query.is_empty() {
                        p.accent
                    } else {
                        p.fg_muted
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.backups_panel.query).appearance(false)),
                )
                .when(!backups_query.is_empty(), |el| {
                    el.child(
                        div()
                            .id("tb-clear-bk-search")
                            .test_support()
                            .w(px(18.))
                            .h(px(18.))
                            .rounded_full()
                            .bg(p.surface_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(p.fg_muted)
                            .hover(move |s| s.text_color(p.fg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.backups_panel
                                    .query
                                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Close).size(px(10.))),
                    )
                })
                .when(backups_query.is_empty(), |el| el.child(kbd_badge("⌘K", p)))
                .into_any_element(),
            _ => h_flex()
                .id("tb-jump-search")
                .test_support()
                .flex_1()
                .max_w(px(320.))
                .h(px(30.))
                .items_center()
                .justify_between()
                .px_2p5()
                .rounded_lg()
                .border_1()
                .border_color(p.border)
                .bg(p.surface_subtle)
                .cursor_pointer()
                .hover(move |s| s.border_color(p.border_strong).bg(p.surface_hover))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.switch_view(ActiveView::Routes, cx);
                    let handle = this.routes.search_input.read(cx).focus_handle(cx);
                    window.focus(&handle, cx);
                }))
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Icon::new(IconName::Search)
                                .size(px(13.))
                                .text_color(p.fg_muted),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .child("搜索规则、App 或域名…"),
                        ),
                )
                .child(kbd_badge("⌘K", p))
                .into_any_element(),
        };

        let is_creating =
            self.routes.inspector_open && self.routes.inspector_mode == Some(InspectorMode::CreateRule);

        h_flex()
            .w_full()
            .h(px(52.))
            .flex_shrink_0()
            .px_4()
            .gap_3()
            .justify_between()
            .items_center()
            .bg(p.surface)
            .border_b_1()
            .border_color(p.border)
            // On Windows an OS title bar is drawn, so keep the toolbar in the client area
            // (HTCLIENT) — marking it Drag makes WM_NCHITTEST return HTCAPTION and breaks clicks.
            .when(cfg!(target_os = "macos"), |el| {
                el.window_control_area(WindowControlArea::Drag)
            })
            // Left Breadcrumb
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_muted)
                            .child(crumb_parent),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.fg_muted.opacity(0.45))
                            .child("/"),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child(crumb_current),
                    )
                    .when(
                        self.capture.phase == CapturePhase::Recording
                            && self.active_view != ActiveView::TrafficCapture,
                        |el| {
                            let elapsed = format_capture_duration(self.capture.elapsed_secs);
                            el.child(
                                h_flex()
                                    .id("tb-capture-return-pill")
                                    .test_support()
                                    .ml_2()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_full()
                                    .bg(p.danger.opacity(if p.is_dark { 0.18 } else { 0.10 }))
                                    .border_1()
                                    .border_color(p.danger.opacity(0.40))
                                    .items_center()
                                    .gap_1p5()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.danger)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.danger.opacity(0.22)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.switch_view(ActiveView::TrafficCapture, cx);
                                    }))
                                    .child(breathing_dot("tb-cap-dot", px(6.), p.danger))
                                    .child(format!("后台捕获中 {elapsed} · 返回")),
                            )
                        },
                    ),
            )
            // Centered Pill Search
            .child(search_bar)
            // Right Actions
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .when(self.active_view == ActiveView::Routes, |el| {
                        el.child(
                            h_flex()
                                .id("tb-toggle-bundles")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(if self.routes.bundles_open {
                                    p.accent
                                } else {
                                    p.border_strong
                                })
                                .bg(if self.routes.bundles_open {
                                    p.accent_soft
                                } else {
                                    p.surface
                                })
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if self.routes.bundles_open {
                                    p.accent
                                } else {
                                    p.fg_secondary
                                })
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(p.surface_hover)
                                        .text_color(p.fg)
                                        .border_color(p.border_strong)
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.routes.bundles_open = !this.routes.bundles_open;
                                    if !this.routes.bundles_open {
                                        this.routes.selected_bundle_id = None;
                                    }
                                    cx.notify();
                                }))
                                .child(Icon::new(IconName::Star).size(px(12.)).text_color(
                                    if self.routes.bundles_open {
                                        p.accent
                                    } else {
                                        p.fg_muted
                                    },
                                ))
                                .child("服务包"),
                        )
                        .child(
                            h_flex()
                                .id("tb-new-rule")
                                .test_support()
                                .h(px(30.))
                                .px_3()
                                .rounded_lg()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .when(!is_creating, |el| {
                                    el.bg(p.primary_bg())
                                        .text_color(p.accent_fg)
                                        .shadow(p.accent_shadows())
                                        .hover(move |s| s.bg(p.primary_bg_hover()))
                                })
                                .when(is_creating, |el| {
                                    el.bg(p.accent_soft)
                                        .border_1()
                                        .border_color(p.accent.opacity(0.5))
                                        .text_color(p.accent)
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.routes.inspector_open
                                        && this.routes.inspector_mode == Some(InspectorMode::CreateRule)
                                    {
                                        this.set_inspector_open(false, cx);
                                    } else {
                                        this.open_composer(window, cx);
                                    }
                                }))
                                .child(
                                    Icon::new(IconName::Plus).size(px(13.)).text_color(
                                        if is_creating { p.accent } else { p.accent_fg },
                                    ),
                                )
                                .child("新增规则"),
                        )
                    })
                    .when(self.active_view == ActiveView::LiveTraffic, |el| {
                        el.child(
                            h_flex()
                                .id("tb-refresh-traffic")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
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
                                .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_live_traffic(cx);
                                }))
                                .when(self.traffic.loading, |el| {
                                    el.child(spinning_icon("tb-lt-spin", px(12.), p.accent))
                                })
                                .when(!self.traffic.loading, |el| {
                                    el.child(
                                        Icon::new(IconName::RefreshCw)
                                            .size(px(12.))
                                            .text_color(p.accent),
                                    )
                                })
                                .child(if self.traffic.loading {
                                    "拉取中…"
                                } else {
                                    "刷新请求"
                                }),
                        )
                    })
                    .when(self.active_view == ActiveView::Subscriptions, |el| {
                        let priv_on = self.subs.privacy_mode;
                        el.child(
                            h_flex()
                                .id("tb-subs-privacy")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(if priv_on {
                                    p.border_strong
                                } else {
                                    p.warning.opacity(0.6)
                                })
                                .bg(if priv_on {
                                    p.surface
                                } else {
                                    p.warning.opacity(0.12)
                                })
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if priv_on { p.fg } else { p.warning })
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(if priv_on {
                                        p.surface_hover
                                    } else {
                                        p.warning.opacity(0.18)
                                    })
                                    .border_color(if priv_on { p.accent } else { p.warning })
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_subscriptions_privacy(cx);
                                }))
                                .child(
                                    Icon::new(if priv_on {
                                        IconName::EyeOff
                                    } else {
                                        IconName::Eye
                                    })
                                    .size(px(12.))
                                    .text_color(if priv_on { p.accent } else { p.warning }),
                                )
                                .child(if priv_on {
                                    "隐私保护"
                                } else {
                                    "链接可见"
                                }),
                        )
                        .child(
                            h_flex()
                                .id("tb-update-ext")
                                .test_support()
                                .h(px(30.))
                                .px_3()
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
                                    this.refresh_external_resources(cx);
                                }))
                                .when(self.ext_loading, |el| {
                                    el.child(spinning_icon("tb-ext-spin", px(12.), p.accent_fg))
                                })
                                .when(!self.ext_loading, |el| {
                                    el.child(
                                        Icon::new(IconName::RefreshCw)
                                            .size(px(12.))
                                            .text_color(p.accent_fg),
                                    )
                                })
                                .child(if self.ext_loading {
                                    "更新中…"
                                } else {
                                    "更新全部外部资源"
                                }),
                        )
                    })
                    .when(self.active_view == ActiveView::ChangesAndBackups, |el| {
                        let priv_on = self.backups_panel.privacy_mode;
                        el.child(
                            h_flex()
                                .id("tb-backups-privacy")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(if priv_on {
                                    p.border_strong
                                } else {
                                    p.warning.opacity(0.6)
                                })
                                .bg(if priv_on {
                                    p.surface
                                } else {
                                    p.warning.opacity(0.12)
                                })
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if priv_on { p.fg } else { p.warning })
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(if priv_on {
                                        p.surface_hover
                                    } else {
                                        p.warning.opacity(0.18)
                                    })
                                    .border_color(if priv_on { p.accent } else { p.warning })
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_backups_privacy(cx);
                                }))
                                .child(
                                    Icon::new(if priv_on {
                                        IconName::EyeOff
                                    } else {
                                        IconName::Eye
                                    })
                                    .size(px(12.))
                                    .text_color(if priv_on { p.accent } else { p.warning }),
                                )
                                .child(if priv_on {
                                    "隐私保护"
                                } else {
                                    "明文预览"
                                }),
                        )
                        .child(
                            h_flex()
                                .id("tb-new-backup")
                                .test_support()
                                .h(px(30.))
                                .px_3()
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
                                    this.create_backup_now(cx);
                                }))
                                .child(
                                    Icon::new(IconName::GalleryVerticalEnd)
                                        .size(px(12.))
                                        .text_color(p.accent_fg),
                                )
                                .child("创建快照备份"),
                        )
                    })
                    .when(self.active_view == ActiveView::FinalConfig, |el| {
                        el.child(
                            h_flex()
                                .id("tb-toggle-private")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(p.surface)
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(p.fg_secondary)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_private_links = !this.show_private_links;
                                    cx.notify();
                                }))
                                .child(
                                    Icon::new(if self.show_private_links {
                                        IconName::EyeOff
                                    } else {
                                        IconName::Eye
                                    })
                                    .size(px(12.5))
                                    .text_color(p.fg_muted),
                                )
                                .child(if self.show_private_links {
                                    "隐藏私有链接"
                                } else {
                                    "显示私有链接"
                                }),
                        )
                        .child(
                            h_flex()
                                .id("tb-final-import")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(p.surface)
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(p.fg_secondary)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_import_picker(cx);
                                }))
                                .child(
                                    Icon::new(IconName::FolderOpen)
                                        .size(px(12.))
                                        .text_color(p.fg_muted),
                                )
                                .child("导入配置"),
                        )
                        .when(
                            Self::services(cx).capabilities.supports_core_lifecycle,
                            |el| {
                            el.child(
                                h_flex()
                                    .id("tb-mihomo-core-btn")
                                    .test_support()
                                    .h(px(30.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface)
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(p.fg_secondary)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_mihomo_core_modal(window, cx);
                                    }))
                                    .child(
                                        Icon::new(IconName::Inspector)
                                            .size(px(12.))
                                            .text_color(p.fg_muted),
                                    )
                                    .child("mihomo 内核"),
                            )
                        })
                        .when(cfg!(target_os = "windows"), |el| {
                            let modal = self.app_update_modal.read(cx);
                            let has_update = modal.has_update();
                            let checking = modal.is_checking();
                            let label = if has_update {
                                format!("更新到 {}", modal.latest_tag())
                            } else if checking {
                                "检查中…".to_string()
                            } else {
                                "检查更新".to_string()
                            };
                            el.child(
                                h_flex()
                                    .id("tb-check-update-btn")
                                    .test_support()
                                    .h(px(30.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if has_update { p.accent } else { p.border_strong })
                                    .bg(if has_update { p.accent_soft } else { p.surface })
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(if has_update {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if has_update { p.accent } else { p.fg_secondary })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_app_update_modal(window, cx);
                                    }))
                                    .when(checking, |el| {
                                        el.child(spinning_icon("tb-update-spin", px(12.), p.accent))
                                    })
                                    .when(!checking, |el| {
                                        el.child(
                                            Icon::new(IconName::RefreshCw)
                                                .size(px(12.))
                                                .text_color(if has_update { p.accent } else { p.fg_muted }),
                                        )
                                    })
                                    .child(label)
                                    .when(has_update, |el| {
                                        el.child(
                                            div()
                                                .w(px(6.))
                                                .h(px(6.))
                                                .rounded_full()
                                                .bg(p.accent),
                                        )
                                    }),
                            )
                        })
                        .child(
                            h_flex()
                                .id("tb-final-export")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(p.surface)
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(p.fg_secondary)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_export_modal(cx);
                                }))
                                .child(
                                    Icon::new(IconName::ExternalLink)
                                        .size(px(12.))
                                        .text_color(p.fg_muted),
                                )
                                .child("导出配置"),
                        )
                        .child(
                            h_flex()
                                .id("tb-copy-final")
                                .test_support()
                                .h(px(30.))
                                .px_3()
                                .rounded_lg()
                                .bg(p.primary_bg())
                                .text_color(p.accent_fg)
                                .shadow(p.accent_shadows())
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.primary_bg_hover()))
                                .on_click(cx.listener(|this, _, _, cx| this.copy_final_config(cx)))
                                .child(
                                    Icon::new(IconName::Copy)
                                        .size(px(12.))
                                        .text_color(p.accent_fg),
                                )
                                .child("复制配置"),
                        )
                    })
                    // Subtle Undo icon button
                    .when(undo_len > 0, |el| {
                        el.child(
                            h_flex()
                                .id("tb-undo")
                                .test_support()
                                .h(px(30.))
                                .px_2()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(p.surface)
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(p.fg_secondary)
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(p.surface_hover)
                                        .text_color(p.fg)
                                        .border_color(p.accent)
                                })
                                .on_click(cx.listener(|this, _, window, cx| this.undo(window, cx)))
                                .child(Icon::new(IconName::Undo2).size(px(12.5)))
                                .child(format!("{undo_len}")),
                        )
                    })
                    // Collapsible Inspector / Diagnosis Drawer Toggle on Routes & DNS views
                    .when(
                        matches!(self.active_view, ActiveView::Routes | ActiveView::Dns),
                        |el| {
                            let is_open = if self.active_view == ActiveView::Dns {
                                self.dns.drawer_open
                            } else {
                                self.routes.inspector_open
                            };
                            el.child(
                                div()
                                    .id("tb-toggle-inspector")
                                    .test_support()
                                    .w(px(30.))
                                    .h(px(30.))
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if is_open {
                                        p.accent.opacity(0.45)
                                    } else {
                                        p.border_strong
                                    })
                                    .bg(if is_open { p.accent_soft } else { p.surface })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(p.surface_hover).border_color(p.accent.opacity(0.6))
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if this.active_view == ActiveView::Dns {
                                            this.toggle_dns_drawer(cx);
                                        } else {
                                            this.toggle_inspector(window, cx);
                                        }
                                    }))
                                    .child(
                                        Icon::new(if is_open {
                                            IconName::PanelRightClose
                                        } else {
                                            IconName::PanelRightOpen
                                        })
                                        .size(px(14.))
                                        .text_color(
                                            if is_open { p.accent } else { p.fg_secondary },
                                        ),
                                    ),
                            )
                        },
                    ),
            )
    }

}
