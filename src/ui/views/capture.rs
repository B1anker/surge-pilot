use super::super::capture::{EffectiveCaptureExit, PlannedCaptureRule, format_capture_duration};
use super::super::state::{
    AppRouteScope, CaptureExitSelection, CaptureFilter, CapturePhase, ExitPickerTab,
    WinProcessMatch,
};
use super::*;
use crate::surge::capture::{
    BrowserFilter, CaptureMode, CapturedAppSummary, DomainMatchKind, DomainTier,
    SubscriptionExitOption, SummarizedDomainGroup,
};
use crate::surge::proxies::extract_rate_badge;

impl SurgePilotApp {
    pub(in crate::ui) fn render_capture_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let is_done = self.capture.phase == CapturePhase::Done;

        let header = self.render_capture_header_card(p, cx);
        let phase_body: AnyElement = match self.capture.phase {
            CapturePhase::Idle => self.render_capture_idle_guide(p, cx).into_any_element(),
            CapturePhase::Recording => self.render_capture_recording_card(p, cx).into_any_element(),
            CapturePhase::Done => self.render_capture_results_area(p, cx).into_any_element(),
        };

        let bottom_dock = is_done.then(|| self.render_capture_bottom_dock(p, cx));
        let preview_sheet =
            (is_done && self.capture.preview_open).then(|| self.render_capture_preview_sheet(p, cx));
        let exit_popover =
            (is_done && self.capture.exit_popover_open).then(|| self.render_capture_exit_popover(p, cx));

        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .child(
                div()
                    .id("capture-main-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .p_5()
                            .pb(if is_done { px(32.) } else { px(64.) })
                            .gap_4()
                            .child(header)
                            .child(phase_body),
                    ),
            )
            .children(bottom_dock)
            .children(preview_sheet)
            .children(exit_popover)
    }

    // -------------------------------------------------------------------------
    // Top Capture Control Card (Mode Switch + URL/App Input + Primary Action)
    // -------------------------------------------------------------------------
    fn render_capture_header_card(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let is_web = self.capture.mode == CaptureMode::Web;
        let is_rec = self.capture.phase == CapturePhase::Recording;
        let is_done = self.capture.phase == CapturePhase::Done;
        let is_mihomo = Self::services(cx).capabilities.is_mihomo;
        let raw_url = self.capture.url_input.read(cx).value().trim().to_string();
        let has_url = !raw_url.is_empty();

        let mode_switch = h_flex()
            .p(px(3.))
            .gap(px(2.))
            .rounded_xl()
            .bg(p.surface_subtle)
            .border_1()
            .border_color(p.border)
            .child(
                h_flex()
                    .id("cap-mode-web")
                    .test_support()
                    .px_3()
                    .py_1()
                    .rounded_lg()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .cursor_pointer()
                    .when(is_web, |el| {
                        el.bg(p.surface)
                            .text_color(p.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                            .shadow_xs()
                    })
                    .when(!is_web, |el| {
                        el.text_color(p.fg_muted).hover(move |s| s.text_color(p.fg))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.switch_capture_mode(CaptureMode::Web, cx);
                    }))
                    .child(Icon::new(IconName::Globe).size(px(13.)))
                    .child("网页捕获"),
            )
            .child(
                h_flex()
                    .id("cap-mode-app")
                    .test_support()
                    .px_3()
                    .py_1()
                    .rounded_lg()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .cursor_pointer()
                    .when(!is_web, |el| {
                        el.bg(p.surface)
                            .text_color(p.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                            .shadow_xs()
                    })
                    .when(is_web, |el| {
                        el.text_color(p.fg_muted).hover(move |s| s.text_color(p.fg))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.switch_capture_mode(CaptureMode::App, cx);
                    }))
                    .child(Icon::new(IconName::Cpu).size(px(13.)))
                    .child("App 捕获"),
            );

        let primary_actions: AnyElement = if is_rec {
            let elapsed_str = format_capture_duration(self.capture.elapsed_secs);
            h_flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .child(
                    h_flex()
                        .id("cap-btn-stop")
                        .test_support()
                        .h(px(38.))
                        .px_4()
                        .rounded_xl()
                        .bg(p.danger)
                        .text_color(p.accent_fg)
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.danger.opacity(0.88)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.stop_traffic_capture(window, cx);
                        }))
                        .child(div().w(px(8.)).h(px(8.)).rounded(px(2.)).bg(p.accent_fg))
                        .child(format!("停止并归纳 ({elapsed_str})")),
                )
                .child(
                    h_flex()
                        .id("cap-btn-cancel")
                        .test_support()
                        .h(px(38.))
                        .px_3()
                        .rounded_xl()
                        .border_1()
                        .border_color(p.border_strong)
                        .bg(p.surface)
                        .items_center()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.fg_secondary)
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_traffic_capture(cx);
                        }))
                        .child("放弃"),
                )
                .into_any_element()
        } else if is_done {
            h_flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .child(
                    h_flex()
                        .id("cap-btn-append")
                        .test_support()
                        .h(px(38.))
                        .px_3()
                        .rounded_xl()
                        .border_1()
                        .border_color(p.border_strong)
                        .bg(p.surface)
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.fg)
                        .cursor_pointer()
                        .hover(move |s| s.border_color(p.accent).text_color(p.accent))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_traffic_capture(true, window, cx);
                        }))
                        .child(Icon::new(IconName::Plus).size(px(12.5)).text_color(p.accent))
                        .child("追加录制"),
                )
                .child(
                    h_flex()
                        .id("cap-btn-restart")
                        .test_support()
                        .h(px(38.))
                        .px_4()
                        .rounded_xl()
                        .bg(p.primary_bg())
                        .text_color(p.accent_fg)
                        .shadow(p.accent_shadows())
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.primary_bg_hover()))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_traffic_capture(false, window, cx);
                        }))
                        .child(Icon::new(IconName::RefreshCw).size(px(12.5)))
                        .child("重新捕获"),
                )
                .into_any_element()
        } else {
            h_flex()
                .id("cap-btn-start")
                .test_support()
                .h(px(38.))
                .px_4()
                .rounded_xl()
                .bg(p.primary_bg())
                .text_color(p.accent_fg)
                .shadow(p.accent_shadows())
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .hover(move |s| s.bg(p.primary_bg_hover()))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.start_traffic_capture(false, window, cx);
                }))
                .child(if is_web && has_url {
                    Icon::new(IconName::ExternalLink)
                        .size(px(13.))
                        .text_color(p.accent_fg)
                        .into_any_element()
                } else {
                    color_dot(p.accent_fg, px(7.)).into_any_element()
                })
                .child(if is_web && has_url {
                    "打开网页并捕获"
                } else {
                    "开始捕获"
                })
                .into_any_element()
        };

        let target_control: AnyElement = if is_web {
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .h(px(38.))
                        .items_center()
                        .gap_1p5()
                        .pl_3()
                        .pr_2()
                        .rounded_xl()
                        .border_1()
                        .border_color(if has_url {
                            p.accent.opacity(0.55)
                        } else {
                            p.border_strong
                        })
                        .bg(p.surface_subtle)
                        .child(
                            Icon::new(IconName::Globe)
                                .size(px(14.))
                                .text_color(if has_url { p.accent } else { p.fg_muted }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.capture.url_input).appearance(false)),
                        )
                        .when(has_url && !is_rec, |el| {
                            el.child(
                                div()
                                    .id("cap-clear-url")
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
                                        this.capture
                                            .url_input
                                            .update(cx, |inp, cx| inp.set_value("", window, cx));
                                        cx.notify();
                                    }))
                                    .child(Icon::new(IconName::Close).size(px(10.))),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .id("cap-browser-filter-btn")
                        .test_support()
                        .h(px(38.))
                        .px_3()
                        .rounded_xl()
                        .border_1()
                        .border_color(if self.capture.browser_menu_open {
                            p.accent
                        } else {
                            p.border_strong
                        })
                        .bg(p.surface_subtle)
                        .items_center()
                        .gap_1p5()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(p.fg_secondary)
                        .when(!is_rec, |el| {
                            el.cursor_pointer()
                                .hover(move |s| s.border_color(p.accent).text_color(p.fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.capture.browser_menu_open =
                                        !this.capture.browser_menu_open;
                                    cx.notify();
                                }))
                        })
                        .child(self.capture.browser_filter.short_label())
                        .child(
                            Icon::new(IconName::ChevronDown)
                                .size(px(11.5))
                                .text_color(p.fg_muted),
                        ),
                )
                .into_any_element()
        } else {
            h_flex()
                .id("cap-app-target-btn")
                .test_support()
                .flex_1()
                .min_w_0()
                .h(px(38.))
                .px_3()
                .rounded_xl()
                .border_1()
                .border_color(if self.capture.app_picker_open {
                    p.accent
                } else {
                    p.border_strong
                })
                .bg(p.surface_subtle)
                .items_center()
                .justify_between()
                .gap_2()
                .when(!is_rec, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.border_color(p.accent))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.capture.app_picker_open = !this.capture.app_picker_open;
                            if this.capture.app_picker_open {
                                this.ensure_apps_scanned(cx);
                            }
                            cx.notify();
                        }))
                })
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(Icon::new(IconName::Cpu).size(px(14.)).text_color(p.accent))
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .flex_shrink_0()
                                .child("目标 App:"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.fg)
                                .truncate()
                                .child(self.capture.target_app_label.clone()),
                        ),
                )
                .child(
                    Icon::new(IconName::ChevronDown)
                        .size(px(12.))
                        .text_color(p.fg_muted),
                )
                .into_any_element()
        };

        // Optional inline browser filter picker strip
        let browser_picker: Option<AnyElement> =
            (is_web && self.capture.browser_menu_open && !is_rec).then(|| {
                let pills: Vec<_> = BrowserFilter::options_for_platform()
                    .iter()
                    .enumerate()
                    .map(|(idx, &bf)| {
                        let active = self.capture.browser_filter == bf;
                        div()
                            .id(SharedString::from(format!("cap-bf-opt-{idx}")))
                            .px_2p5()
                            .py_1()
                            .rounded_lg()
                            .border_1()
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
                                    .hover(move |s| s.border_color(p.accent).text_color(p.fg))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.capture.browser_filter = bf;
                                this.capture.browser_menu_open = false;
                                cx.notify();
                            }))
                            .child(bf.label())
                    })
                    .collect();

                h_flex()
                    .w_full()
                    .p_2p5()
                    .rounded_xl()
                    .bg(p.surface_subtle)
                    .border_1()
                    .border_color(p.border)
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.fg_muted)
                            .mr_1()
                            .child("捕获指定浏览器进程:"),
                    )
                    .children(pills)
                    .into_any_element()
            });

        // Optional inline target App picker
        let app_picker: Option<AnyElement> =
            (!is_web && self.capture.app_picker_open && !is_rec).then(|| {
                self.render_capture_target_app_picker(p, cx)
            });

        // Bottom strip: quick examples when Idle (Web) OR capture metadata when Done
        let footer_strip: Option<AnyElement> = if is_done {
            let domain_cnt = self.capture_current_domains().len();
            let req_cnt = self.capture.summary.total_requests;
            let noise_cnt = self.capture.summary.filtered_noise_roots;
            let dur = format_capture_duration(self.capture.last_duration_secs);
            Some(
                h_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(p.border)
                    .justify_between()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .flex_wrap()
                            .gap_3()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_color(p.fg)
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(color_dot(p.success, px(6.)))
                                    .child(format!("上次捕获 {dur}")),
                            )
                            .child(format!("共 {req_cnt} 次请求"))
                            .child(format!("归并 {domain_cnt} 个主域名"))
                            .when(noise_cnt > 0, |el| {
                                el.child(format!("自动降噪 {noise_cnt} 项"))
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.fg_muted)
                            .child(if is_mihomo {
                                "数据来源: mihomo /connections 实时追踪"
                            } else {
                                "数据来源: surge-cli 实时请求记录"
                            }),
                    )
                    .into_any_element(),
            )
        } else if is_web && !is_rec {
            let examples = ["https://www.figma.com", "https://claude.ai", "https://www.youtube.com"];
            let chips: Vec<_> = examples
                .into_iter()
                .map(|url| {
                    let label = url.trim_start_matches("https://");
                    div()
                        .id(SharedString::from(format!("cap-ex-{label}")))
                        .px_2p5()
                        .py_0p5()
                        .rounded_full()
                        .border_1()
                        .border_color(p.border)
                        .bg(p.surface_subtle)
                        .text_size(px(11.))
                        .text_color(p.fg_secondary)
                        .cursor_pointer()
                        .hover(move |s| {
                            s.bg(p.accent_soft)
                                .text_color(p.accent)
                                .border_color(p.accent.opacity(0.5))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.capture
                                .url_input
                                .update(cx, |inp, cx| inp.set_value(url.to_string(), window, cx));
                            cx.notify();
                        }))
                        .child(label)
                })
                .collect();
            Some(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.fg_muted)
                            .child("快速填入:"),
                    )
                    .children(chips)
                    .into_any_element(),
            )
        } else {
            None
        };

        card(p)
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(mode_switch)
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.fg_muted)
                            .child(if is_web {
                                "使用真实浏览器访问（保留登录态），自动采样基线过滤后台噪音"
                            } else {
                                "录制窗口内新建请求，完整保留全部域名并自动合并 Helper 子进程"
                            }),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2p5()
                    .child(target_control)
                    .child(primary_actions),
            )
            .children(browser_picker)
            .children(app_picker)
            .children(footer_strip)
            .into_any_element()
    }

    fn render_capture_target_app_picker(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let q = self
            .capture
            .app_picker_search
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let is_mihomo = Self::services(cx).capabilities.is_mihomo;

        let apps: Vec<_> = self
            .apps_cache
            .installed
            .iter()
            .filter(|a| {
                q.is_empty()
                    || a.name.to_lowercase().contains(&q)
                    || a.executable.to_lowercase().contains(&q)
                    || a.bundle_path.to_lowercase().contains(&q)
            })
            .take(24)
            .collect();

        let all_active = self.capture.target_app_key.is_none();
        let mut rows: Vec<AnyElement> = Vec::new();
        rows.push(
            h_flex()
                .id("cap-target-app-all")
                .w_full()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(p.border)
                .items_center()
                .justify_between()
                .cursor_pointer()
                .when(all_active, |el| el.bg(p.accent_soft))
                .when(!all_active, |el| el.hover(move |s| s.bg(p.surface_hover)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.capture.target_app_key = None;
                    this.capture.target_app_label = "全部活跃 App（录完再选）".to_string();
                    this.capture.app_picker_open = false;
                    cx.notify();
                }))
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(IconName::Globe).size(px(14.)).text_color(p.accent))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.fg)
                                .child("全部活跃 App（推荐 · 录完再按活跃列表筛选）"),
                        ),
                )
                .when(all_active, |el| {
                    el.child(Icon::new(IconName::Check).size(px(13.)).text_color(p.accent))
                })
                .into_any_element(),
        );

        for (idx, app) in apps.into_iter().enumerate() {
            let key = if is_mihomo {
                app.executable.clone()
            } else {
                app.bundle_path.clone()
            };
            let label = format!("{} · {}", app.name, key);
            let active = self.capture.target_app_key.as_deref() == Some(key.as_str());
            let icon = self.resolve_app_icon(&app.bundle_path);
            let key_click = key.clone();
            let label_click = label.clone();

            rows.push(
                h_flex()
                    .id(SharedString::from(format!("cap-target-app-{idx}")))
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(p.border)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .cursor_pointer()
                    .when(active, |el| el.bg(p.accent_soft))
                    .when(!active, |el| el.hover(move |s| s.bg(p.surface_hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.capture.target_app_key = Some(key_click.clone());
                        this.capture.target_app_label = label_click.clone();
                        this.capture.app_picker_open = false;
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(if let Some(img_handle) = icon {
                                img(img_handle)
                                    .w(px(20.))
                                    .h(px(20.))
                                    .rounded(px(5.))
                                    .flex_shrink_0()
                                    .into_any_element()
                            } else {
                                div()
                                    .w(px(20.))
                                    .h(px(20.))
                                    .rounded(px(5.))
                                    .bg(p.surface_subtle)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(
                                        Icon::new(IconName::Cpu)
                                            .size(px(11.))
                                            .text_color(p.fg_muted),
                                    )
                                    .into_any_element()
                            })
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
                                    .text_size(px(11.))
                                    .text_color(p.fg_muted)
                                    .truncate()
                                    .child(key),
                            ),
                    )
                    .when(active, |el| {
                        el.child(Icon::new(IconName::Check).size(px(13.)).text_color(p.accent))
                    })
                    .into_any_element(),
            );
        }

        v_flex()
            .w_full()
            .rounded_xl()
            .border_1()
            .border_color(p.border_strong)
            .bg(p.surface)
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .bg(p.surface_subtle)
                    .border_b_1()
                    .border_color(p.border)
                    .items_center()
                    .gap_2()
                    .child(Icon::new(IconName::Search).size(px(12.5)).text_color(p.fg_muted))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.capture.app_picker_search).appearance(false)),
                    ),
            )
            .child(
                div()
                    .id("cap-target-app-scroll")
                    .w_full()
                    .max_h(px(184.))
                    .overflow_y_scrollbar()
                    .child(v_flex().w_full().children(rows)),
            )
            .into_any_element()
    }

    // -------------------------------------------------------------------------
    // Idle 3-Step Onboarding Card
    // -------------------------------------------------------------------------
    fn render_capture_idle_guide(&self, p: Palette, _cx: &mut Context<Self>) -> AnyElement {
        let is_web = self.capture.mode == CaptureMode::Web;
        let step_card = |num: &'static str, title: &'static str, desc: &'static str| {
            v_flex()
                .flex_1()
                .min_w_0()
                .p_3p5()
                .gap_1p5()
                .rounded_xl()
                .bg(p.surface_subtle)
                .border_1()
                .border_color(p.border)
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.accent)
                        .child(format!("{num}. {title}")),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.fg_muted)
                        .child(desc),
                )
        };

        card(p)
            .p_8()
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .child(
                div()
                    .w(px(48.))
                    .h(px(48.))
                    .rounded_2xl()
                    .bg(p.accent_soft)
                    .border_1()
                    .border_color(p.accent.opacity(0.24))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(if is_web { IconName::Globe } else { IconName::Cpu })
                            .size(px(22.))
                            .text_color(p.accent),
                    ),
            )
            .child(
                v_flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.fg)
                            .child(if is_web {
                                "用真实浏览器访问，捕获网页触发的全部域名请求"
                            } else {
                                "录制任意 App 的实时网络请求，按整 App 或域名快速分流"
                            }),
                    )
                    .child(
                        div()
                            .max_w(px(560.))
                            .text_center()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child(if is_web {
                                "输入网址点「打开网页并捕获」（或留空直接刷新已打开的慢页面）。完成操作后点「停止并归纳」，自动归并主域名、标出当前路由并过滤后台噪音。"
                            } else {
                                "点击「开始捕获」后切去操作目标 App，无需提前知道 Helper 子进程名。停止后可一键将整 App 或勾选域名路由至指定订阅或策略组。"
                            }),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .max_w(px(720.))
                    .gap_3()
                    .items_stretch()
                    .child(step_card(
                        "1",
                        "真实环境录制",
                        "保留浏览器真实登录态与 Cookie，录制前自动采样后台基线用于去噪",
                    ))
                    .child(step_card(
                        "2",
                        "智能归并诊断",
                        "按主域名折叠、展示当前直连/兜底命中，共享 CDN 自动提示防误伤",
                    ))
                    .child(step_card(
                        "3",
                        "一键走指定订阅",
                        "自动复用或新建订阅策略组（走订阅默认节点），全链路备份支持撤销",
                    )),
            )
            .into_any_element()
    }

    // -------------------------------------------------------------------------
    // Recording Live Stream Card
    // -------------------------------------------------------------------------
    fn render_capture_recording_card(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let mono = cx.theme().mono_font_family.clone();
        let elapsed_str = format_capture_duration(self.capture.elapsed_secs);
        let total_reqs = self.capture.raw_requests.len();
        let unique_hosts: std::collections::HashSet<&str> = self
            .capture
            .raw_requests
            .values()
            .map(|r| r.host.as_str())
            .collect();
        let host_cnt = unique_hosts.len();
        let noise_cnt = self.capture.filtered_noise_live;
        let is_mihomo = Self::services(cx).capabilities.is_mihomo;

        let feed_rows: Vec<AnyElement> = self
            .capture
            .live_feed
            .iter()
            .enumerate()
            .map(|(idx, req)| {
                let root = crate::surge::capture::extract_root_domain(&req.host);
                let is_noise = self.capture.baseline_roots.contains(&root);
                let route_txt = if req.rule.is_empty() {
                    req.policy_group.clone()
                } else {
                    format!("{} · {}", req.policy_group, req.rule)
                };
                h_flex()
                    .id(SharedString::from(format!("cap-feed-{idx}-{}", req.id)))
                    .w_full()
                    .px_3p5()
                    .py_2()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .border_t_1()
                    .border_color(p.border)
                    .when(is_noise, |el| el.opacity(0.5))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(px(5.))
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_size(px(10.5))
                                    .text_color(p.fg_secondary)
                                    .flex_shrink_0()
                                    .child(req.display_process()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg)
                                    .truncate()
                                    .child(req.host.clone()),
                            )
                            .when(is_noise, |el| {
                                el.child(
                                    div()
                                        .px_1p5()
                                        .py(px(0.5))
                                        .rounded_full()
                                        .bg(p.surface_subtle)
                                        .text_size(px(10.))
                                        .text_color(p.fg_muted)
                                        .flex_shrink_0()
                                        .child("疑似噪音"),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.fg_muted)
                                    .child(route_txt),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_family(mono.clone())
                                    .text_color(p.fg_secondary)
                                    .child(format_bytes(req.total_bytes())),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        let show_empty_hint = self.capture.elapsed_secs >= 5 && total_reqs == 0;

        card(p)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .bg(p.danger.opacity(if p.is_dark { 0.14 } else { 0.08 }))
                    .border_b_1()
                    .border_color(p.danger.opacity(0.26))
                    .justify_between()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(breathing_dot("cap-live-rec-dot", px(7.), p.danger))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.danger)
                                    .child("正在实时监听新建请求"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .text_color(p.fg)
                                    .child(format!(
                                        "已持续 {elapsed_str} · 捕获 {total_reqs} 次请求 · {host_cnt} 个域名"
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.fg_secondary)
                            .child(format!("基线噪音 {noise_cnt} 条（停止后自动折叠保留）")),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .p_4()
                    .gap_3()
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded_xl()
                            .bg(p.surface_subtle)
                            .border_1()
                            .border_color(p.border)
                            .text_xs()
                            .text_color(p.fg_secondary)
                            .child(if self.capture.mode == CaptureMode::Web {
                                "现在可以切到浏览器刷新、登录或点击卡顿页面，完成后切回本窗口点上方红色「停止并归纳」。"
                            } else {
                                "现在可以切到目标 App 触发加载或卡顿操作，完成后切回本窗口点上方红色「停止并归纳」。"
                            }),
                    )
                    .when_some(self.capture.last_error.clone(), |el, err| {
                        el.child(
                            h_flex()
                                .px_3()
                                .py_2()
                                .rounded_xl()
                                .bg(p.danger.opacity(0.10))
                                .border_1()
                                .border_color(p.danger.opacity(0.28))
                                .items_center()
                                .gap_2()
                                .text_xs()
                                .text_color(p.danger)
                                .child(Icon::new(IconName::TriangleAlert).size(px(13.)))
                                .child(err),
                        )
                    })
                    .when(show_empty_hint, |el| {
                        el.child(
                            h_flex()
                                .px_3()
                                .py_2p5()
                                .rounded_xl()
                                .bg(p.warning.opacity(0.10))
                                .border_1()
                                .border_color(p.warning.opacity(0.32))
                                .items_center()
                                .gap_2()
                                .text_xs()
                                .text_color(p.warning)
                                .child(Icon::new(IconName::TriangleAlert).size(px(13.5)))
                                .child(if is_mihomo {
                                    "暂未捕获到新请求：请确认 mihomo 系统代理或 TUN 已开启且接管了目标应用。"
                                } else {
                                    "暂未捕获到新请求：请确认 Surge 系统代理或增强模式已开启，并在浏览器/App 中触发网络访问。"
                                }),
                        )
                    })
                    .when(!feed_rows.is_empty(), |el| {
                        el.child(
                            v_flex()
                                .w_full()
                                .rounded_xl()
                                .border_1()
                                .border_color(p.border)
                                .bg(p.surface)
                                .overflow_hidden()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .px_3p5()
                                        .py_1p5()
                                        .bg(p.surface_subtle)
                                        .justify_between()
                                        .text_size(px(11.))
                                        .text_color(p.fg_muted)
                                        .child("实时捕获流（最新在前）")
                                        .child("进程 · 域名 · 当前路由 · 流量"),
                                )
                                .children(feed_rows),
                        )
                    }),
            )
            .into_any_element()
    }

    // -------------------------------------------------------------------------
    // Summarized Results Area (App Scope + Filter Pills + 3-Tier Domain Cards)
    // -------------------------------------------------------------------------
    fn render_capture_results_area(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let is_app_mode = self.capture.mode == CaptureMode::App;
        let read_only_domains =
            is_app_mode && self.capture.app_route_scope == AppRouteScope::WholeApp;

        let app_section = is_app_mode.then(|| self.render_capture_app_section(p, cx));

        let domains = self.capture_current_domains();
        let query = self
            .capture
            .search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();

        let count_all = domains.len();
        let count_direct = domains
            .iter()
            .filter(|d| d.route_group.eq_ignore_ascii_case("DIRECT"))
            .count();
        let count_final = domains
            .iter()
            .filter(|d| d.route_source.eq_ignore_ascii_case("FINAL"))
            .count();
        let count_override = domains
            .iter()
            .filter(|d| d.existing_override.is_some())
            .count();
        let count_selected = domains.iter().filter(|d| d.is_selected()).count();

        let matches_filter = |d: &SummarizedDomainGroup| -> bool {
            if !query.is_empty()
                && !d.root.to_ascii_lowercase().contains(&query)
                && !d
                    .subdomains
                    .iter()
                    .any(|s| s.host.to_ascii_lowercase().contains(&query))
            {
                return false;
            }
            match self.capture.filter {
                CaptureFilter::All => true,
                CaptureFilter::Direct => d.route_group.eq_ignore_ascii_case("DIRECT"),
                CaptureFilter::Final => d.route_source.eq_ignore_ascii_case("FINAL"),
                CaptureFilter::Override => d.existing_override.is_some(),
                CaptureFilter::Selected => d.is_selected(),
            }
        };

        let core: Vec<&SummarizedDomainGroup> = domains
            .iter()
            .filter(|d| d.tier == DomainTier::Core && matches_filter(d))
            .collect();
        let third_party: Vec<&SummarizedDomainGroup> = domains
            .iter()
            .filter(|d| d.tier == DomainTier::ThirdParty && matches_filter(d))
            .collect();
        let noise: Vec<&SummarizedDomainGroup> = domains
            .iter()
            .filter(|d| d.tier == DomainTier::Noise && matches_filter(d))
            .collect();
        let any_filtered = !core.is_empty() || !third_party.is_empty() || !noise.is_empty();

        let filter_specs = [
            (CaptureFilter::All, "cap-flt-all", "全部", count_all),
            (CaptureFilter::Direct, "cap-flt-direct", "直连 (DIRECT)", count_direct),
            (CaptureFilter::Final, "cap-flt-final", "兜底 (FINAL)", count_final),
            (CaptureFilter::Override, "cap-flt-ovr", "已有规则", count_override),
            (CaptureFilter::Selected, "cap-flt-sel", "已勾选", count_selected),
        ];

        let filter_pills: Vec<_> = filter_specs
            .into_iter()
            .map(|(flt, id_str, label, cnt)| {
                let active = self.capture.filter == flt;
                h_flex()
                    .id(id_str)
                    .test_support()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .items_center()
                    .gap_1()
                    .text_size(px(11.5))
                    .cursor_pointer()
                    .when(active, |el| {
                        el.bg(p.fg)
                            .border_color(p.fg)
                            .text_color(p.surface)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |el| {
                        el.bg(p.surface)
                            .border_color(p.border)
                            .text_color(p.fg_secondary)
                            .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.capture.filter = flt;
                        cx.notify();
                    }))
                    .child(label)
                    .child(
                        div()
                            .text_size(px(10.5))
                            .opacity(0.75)
                            .child(cnt.to_string()),
                    )
            })
            .collect();

        let filter_bar = h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(h_flex().items_center().flex_wrap().gap_1p5().children(filter_pills))
            .child(
                h_flex()
                    .w(px(220.))
                    .h(px(30.))
                    .px_2p5()
                    .gap_1p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(p.border_strong)
                    .bg(p.surface)
                    .items_center()
                    .child(Icon::new(IconName::Search).size(px(12.5)).text_color(p.fg_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.capture.search_input).appearance(false)),
                    ),
            );

        let read_only_notice = (read_only_domains && !domains.is_empty()).then(|| {
            h_flex()
                .w_full()
                .px_3p5()
                .py_2()
                .rounded_xl()
                .bg(p.accent_soft)
                .border_1()
                .border_color(p.accent.opacity(0.28))
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(p.accent)
                .child(Icon::new(IconName::CircleAlert).size(px(13.)))
                .child("当前已选择「整 App 分流」，下方域名仅作为参考；如只想分流其中几个域名，请点击上方「仅按下方域名」。")
        });

        let noise_open =
            self.capture.noise_expanded || self.capture.filter != CaptureFilter::All || !query.is_empty();

        let core_card = (!core.is_empty()).then(|| {
            self.render_capture_tier_card(
                "核心与关联域名",
                "默认推荐勾选 · 展开可单独勾选精确子域",
                &core,
                DomainTier::Core,
                false,
                true,
                read_only_domains,
                p,
                cx,
            )
        });
        let third_card = (!third_party.is_empty()).then(|| {
            self.render_capture_tier_card(
                "第三方与共享服务",
                "通用 CDN/云平台 · 建议展开仅勾选目标专属子域",
                &third_party,
                DomainTier::ThirdParty,
                false,
                true,
                read_only_domains,
                p,
                cx,
            )
        });
        let noise_card = (!noise.is_empty()).then(|| {
            self.render_capture_tier_card(
                "统计 / 广告 / 后台基线噪音",
                "默认折叠不勾选，点击可随时检查找回",
                &noise,
                DomainTier::Noise,
                true,
                noise_open,
                read_only_domains,
                p,
                cx,
            )
        });

        let empty_card = (!any_filtered).then(|| {
            card(p)
                .p_8()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.fg)
                        .child(if domains.is_empty() {
                            "本次捕获未记录到匹配的域名请求"
                        } else {
                            "没有符合当前筛选条件的域名"
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .child(if domains.is_empty() {
                            "可点击上方「重新捕获」或将浏览器过滤改为「全部进程（不过滤）」重试"
                        } else {
                            "尝试切换上方筛选胶囊或清空搜索关键词"
                        }),
                )
        });

        v_flex()
            .w_full()
            .gap_3p5()
            .children(app_section)
            .children(read_only_notice)
            .child(filter_bar)
            .children(core_card)
            .children(third_card)
            .children(noise_card)
            .children(empty_card)
            .into_any_element()
    }

    fn render_capture_app_section(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let mono = cx.theme().mono_font_family.clone();
        let is_mihomo = Self::services(cx).capabilities.is_mihomo;

        if self.capture.summary.apps.is_empty() {
            return card(p)
                .p_6()
                .text_center()
                .text_xs()
                .text_color(p.fg_muted)
                .child("本次录制期间未捕获到活跃 App 请求，请点击「重新捕获」后操作目标 App")
                .into_any_element();
        }

        let selected_key = self
            .capture_selected_app()
            .map(|a| a.app_key.clone())
            .unwrap_or_default();

        let app_pills: Vec<AnyElement> = self
            .capture
            .summary
            .apps
            .iter()
            .take(12)
            .enumerate()
            .map(|(idx, app)| {
                let active = app.app_key == selected_key;
                let key = app.app_key.clone();
                let name = app.display_name.clone();
                let icon = self.resolve_app_icon(&app.app_key);

                h_flex()
                    .id(SharedString::from(format!("cap-app-tab-{idx}")))
                    .test_support()
                    .px_2p5()
                    .py_1p5()
                    .rounded_xl()
                    .border_1()
                    .items_center()
                    .gap_2()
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
                            .text_color(p.fg)
                            .hover(move |s| s.bg(p.surface_hover).border_color(p.accent.opacity(0.5)))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.capture.selected_app_key = Some(key.clone());
                        this.capture.app_include_children = true;
                        this.capture.filter = CaptureFilter::All;
                        this.capture.note_input.update(cx, |inp, cx| {
                            inp.set_value(format!("来自捕获: {name}"), window, cx)
                        });
                        cx.notify();
                    }))
                    .child(if let Some(img_h) = icon {
                        img(img_h)
                            .w(px(18.))
                            .h(px(18.))
                            .rounded(px(4.))
                            .flex_shrink_0()
                            .into_any_element()
                    } else {
                        Icon::new(IconName::Cpu)
                            .size(px(13.))
                            .text_color(if active { p.accent } else { p.fg_muted })
                            .into_any_element()
                    })
                    .child(app.display_name.clone())
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_family(mono.clone())
                            .text_color(p.fg_muted)
                            .child(format!("{}次 · {}", app.total_hits, format_bytes(app.total_bytes()))),
                    )
                    .into_any_element()
            })
            .collect();

        let scope_card = self.capture_selected_app().map(|app: &CapturedAppSummary| {
            let is_whole = self.capture.app_route_scope == AppRouteScope::WholeApp;
            let icon = self.resolve_app_icon(&app.app_key);
            let rule_display = if is_mihomo {
                match self.capture.win_process_match {
                    WinProcessMatch::Name => app.exe_name.clone(),
                    WinProcessMatch::Path => {
                        if !app.full_path.is_empty() {
                            app.full_path.clone()
                        } else {
                            app.exe_name.clone()
                        }
                    }
                }
            } else {
                app.rule_value_default.clone()
            };

            card(p)
                .p_4()
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .flex_wrap()
                        .gap_3()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_3()
                                .min_w_0()
                                .flex_1()
                                .child(if let Some(img_h) = icon {
                                    img(img_h)
                                        .w(px(38.))
                                        .h(px(38.))
                                        .rounded_xl()
                                        .flex_shrink_0()
                                        .into_any_element()
                                } else {
                                    div()
                                        .w(px(38.))
                                        .h(px(38.))
                                        .rounded_xl()
                                        .bg(p.accent_soft)
                                        .border_1()
                                        .border_color(p.accent.opacity(0.24))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .child(
                                            Icon::new(IconName::Cpu)
                                                .size(px(18.))
                                                .text_color(p.accent),
                                        )
                                        .into_any_element()
                                })
                                .child(
                                    v_flex()
                                        .min_w_0()
                                        .gap_1()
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
                                                        .child(app.display_name.clone()),
                                                )
                                                .when_some(app.existing_override.clone(), |el, grp| {
                                                    let gcol = p.group_color(&grp);
                                                    el.child(policy_badge(
                                                        format!("已有整 App 规则 · {grp}"),
                                                        gcol,
                                                        p,
                                                    ))
                                                })
                                                .when(app.existing_override.is_none(), |el| {
                                                    el.child(
                                                        div()
                                                            .px_2()
                                                            .py(px(1.))
                                                            .rounded_full()
                                                            .bg(p.surface_subtle)
                                                            .border_1()
                                                            .border_color(p.border)
                                                            .text_size(px(10.5))
                                                            .text_color(p.fg_muted)
                                                            .child("未配置整 App 规则"),
                                                    )
                                                }),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .flex_wrap()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .px_1p5()
                                                        .py(px(1.))
                                                        .rounded(px(5.))
                                                        .bg(p.surface_subtle)
                                                        .font_family(mono.clone())
                                                        .text_size(px(11.))
                                                        .text_color(p.fg_secondary)
                                                        .child(rule_display),
                                                )
                                                .when(!is_mihomo, |el| {
                                                    let on = self.capture.app_include_children;
                                                    let helper_note = if app.helper_count > 0 {
                                                        format!(
                                                            "包含子进程 (include-children · 检测到 {} 个 Helper)",
                                                            app.helper_count
                                                        )
                                                    } else {
                                                        "包含子进程 (include-children)".to_string()
                                                    };
                                                    el.child(
                                                        h_flex()
                                                            .id("cap-app-include-children")
                                                            .items_center()
                                                            .gap_1p5()
                                                            .cursor_pointer()
                                                            .text_size(px(11.5))
                                                            .text_color(p.fg_secondary)
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.capture.app_include_children =
                                                                    !this.capture.app_include_children;
                                                                cx.notify();
                                                            }))
                                                            .child(render_checkbox_box(on, false, p))
                                                            .child(helper_note),
                                                    )
                                                })
                                                .when(is_mihomo, |el| {
                                                    let by_name = self.capture.win_process_match
                                                        == WinProcessMatch::Name;
                                                    el.child(
                                                        h_flex()
                                                            .p(px(2.))
                                                            .rounded_lg()
                                                            .bg(p.surface_subtle)
                                                            .border_1()
                                                            .border_color(p.border)
                                                            .gap(px(2.))
                                                            .child(
                                                                div()
                                                                    .id("cap-win-proc-name")
                                                                    .px_2()
                                                                    .py(px(1.))
                                                                    .rounded_md()
                                                                    .text_size(px(10.5))
                                                                    .cursor_pointer()
                                                                    .when(by_name, |b| {
                                                                        b.bg(p.accent_soft)
                                                                            .text_color(p.accent)
                                                                            .font_weight(FontWeight::SEMIBOLD)
                                                                    })
                                                                    .when(!by_name, |b| {
                                                                        b.text_color(p.fg_muted)
                                                                    })
                                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                                        this.capture.win_process_match =
                                                                            WinProcessMatch::Name;
                                                                        cx.notify();
                                                                    }))
                                                                    .child("进程名 (PROCESS-NAME)"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .id("cap-win-proc-path")
                                                                    .px_2()
                                                                    .py(px(1.))
                                                                    .rounded_md()
                                                                    .text_size(px(10.5))
                                                                    .cursor_pointer()
                                                                    .when(!by_name, |b| {
                                                                        b.bg(p.accent_soft)
                                                                            .text_color(p.accent)
                                                                            .font_weight(FontWeight::SEMIBOLD)
                                                                    })
                                                                    .when(by_name, |b| {
                                                                        b.text_color(p.fg_muted)
                                                                    })
                                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                                        this.capture.win_process_match =
                                                                            WinProcessMatch::Path;
                                                                        cx.notify();
                                                                    }))
                                                                    .child("完整路径 (PROCESS-PATH)"),
                                                            ),
                                                    )
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            h_flex()
                                .p(px(3.))
                                .rounded_xl()
                                .bg(p.surface_subtle)
                                .border_1()
                                .border_color(p.border)
                                .gap(px(2.))
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .id("cap-scope-whole-app")
                                        .test_support()
                                        .px_3()
                                        .py_1p5()
                                        .rounded_lg()
                                        .text_xs()
                                        .cursor_pointer()
                                        .when(is_whole, |el| {
                                            el.bg(p.primary_bg())
                                                .text_color(p.accent_fg)
                                                .font_weight(FontWeight::SEMIBOLD)
                                        })
                                        .when(!is_whole, |el| {
                                            el.text_color(p.fg_muted)
                                                .hover(move |s| s.text_color(p.fg))
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.capture.app_route_scope = AppRouteScope::WholeApp;
                                            cx.notify();
                                        }))
                                        .child("整 App 分流"),
                                )
                                .child(
                                    div()
                                        .id("cap-scope-domains-only")
                                        .test_support()
                                        .px_3()
                                        .py_1p5()
                                        .rounded_lg()
                                        .text_xs()
                                        .cursor_pointer()
                                        .when(!is_whole, |el| {
                                            el.bg(p.primary_bg())
                                                .text_color(p.accent_fg)
                                                .font_weight(FontWeight::SEMIBOLD)
                                        })
                                        .when(is_whole, |el| {
                                            el.text_color(p.fg_muted)
                                                .hover(move |s| s.text_color(p.fg))
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.capture.app_route_scope =
                                                AppRouteScope::DomainsOnly;
                                            cx.notify();
                                        }))
                                        .child("仅按下方域名"),
                                ),
                        ),
                )
        });

        v_flex()
            .w_full()
            .gap_3()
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
                            .mr_1()
                            .child(format!("本次活跃 App ({}):", self.capture.summary.apps.len())),
                    )
                    .children(app_pills),
            )
            .children(scope_card)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_capture_tier_card(
        &self,
        title: &'static str,
        subtitle: &'static str,
        items: &[&SummarizedDomainGroup],
        tier: DomainTier,
        collapsible: bool,
        expanded: bool,
        read_only_domains: bool,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let all_checked = !items.is_empty() && items.iter().all(|d| d.checked);
        let rows: Vec<AnyElement> = if expanded {
            items
                .iter()
                .enumerate()
                .map(|(idx, d)| self.render_capture_domain_row(d, idx, read_only_domains, p, cx))
                .collect()
        } else {
            Vec::new()
        };

        let header = h_flex()
            .id(SharedString::from(format!("cap-tier-hdr-{tier:?}")))
            .w_full()
            .px_3p5()
            .py_2p5()
            .bg(p.surface_subtle)
            .justify_between()
            .items_center()
            .gap_2()
            .when(collapsible, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.bg(p.surface_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.capture.noise_expanded = !this.capture.noise_expanded;
                        cx.notify();
                    }))
            })
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .when(collapsible, |el| {
                        el.child(spring_disclosure_arrow(
                            "cap-noise-disclosure",
                            expanded,
                            px(12.),
                            p.fg_muted,
                        ))
                    })
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child(title),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py(px(0.5))
                            .rounded_full()
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .text_size(px(10.5))
                            .text_color(p.fg_muted)
                            .child(items.len().to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.fg_muted)
                            .truncate()
                            .child(format!("· {subtitle}")),
                    ),
            )
            .when(!read_only_domains && expanded, |el| {
                el.child(
                    div()
                        .id(SharedString::from(format!("cap-tier-all-{tier:?}")))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.accent)
                        .flex_shrink_0()
                        .cursor_pointer()
                        .hover(move |s| s.underline())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.capture_select_tier(tier, !all_checked, cx);
                        }))
                        .child(if all_checked { "取消全选" } else { "全选本组" }),
                )
            });

        card(p)
            .overflow_hidden()
            .flex()
            .flex_col()
            .when(read_only_domains, |el| el.opacity(0.68))
            .child(header)
            .children(rows)
            .into_any_element()
    }

    fn render_capture_domain_row(
        &self,
        d: &SummarizedDomainGroup,
        idx: usize,
        read_only_domains: bool,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mono = cx.theme().mono_font_family.clone();
        let checked_sub_cnt = d.checked_subdomain_count();
        let is_partial = !d.checked && checked_sub_cnt > 0;
        let is_selected = d.is_selected();

        let root_for_check = d.root.clone();
        let root_for_expand = d.root.clone();
        let root_for_title = d.root.clone();
        let root_for_kind = d.root.clone();

        let route_badge = render_capture_route_badge(
            &d.route_group,
            &d.route_source,
            d.existing_override.as_deref(),
            p,
        );

        let sub_rows: Option<AnyElement> = d.expanded.then(|| {
            let children: Vec<AnyElement> = d
                .subdomains
                .iter()
                .enumerate()
                .map(|(s_idx, s)| {
                    let r_sub = d.root.clone();
                    let h_sub = s.host.clone();
                    let route_str = if s.route_source.is_empty() {
                        s.route_group.clone()
                    } else {
                        format!("{} · {}", s.route_group, s.route_source)
                    };
                    h_flex()
                        .id(SharedString::from(format!(
                            "cap-sub-{idx}-{s_idx}-{}",
                            s.host
                        )))
                        .w_full()
                        .pl(px(44.))
                        .pr_3p5()
                        .py_1p5()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .border_t_1()
                        .border_color(p.border.opacity(0.6))
                        .hover(move |st| st.bg(p.surface_hover))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "cap-sub-chk-{idx}-{s_idx}"
                                        )))
                                        .when(!read_only_domains, |el| {
                                            el.cursor_pointer().on_click(cx.listener(
                                                move |this, _, _, cx| {
                                                    this.capture_toggle_subdomain(
                                                        r_sub.clone(),
                                                        h_sub.clone(),
                                                        cx,
                                                    );
                                                },
                                            ))
                                        })
                                        .child(render_checkbox_box(s.checked, false, p)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(mono.clone())
                                        .text_color(p.fg)
                                        .truncate()
                                        .child(s.host.clone()),
                                )
                                .child(
                                    div()
                                        .px_1p5()
                                        .py(px(0.5))
                                        .rounded(px(4.))
                                        .bg(p.surface)
                                        .border_1()
                                        .border_color(p.border)
                                        .text_size(px(10.))
                                        .text_color(p.fg_muted)
                                        .flex_shrink_0()
                                        .child("精确 DOMAIN"),
                                ),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2p5()
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.fg_muted)
                                        .child(route_str),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_family(mono.clone())
                                        .text_color(p.fg_muted)
                                        .child(format!(
                                            "{}次 · {}",
                                            s.hits,
                                            format_bytes(s.total_bytes())
                                        )),
                                ),
                        )
                        .into_any_element()
                })
                .collect();

            v_flex()
                .w_full()
                .bg(p.canvas.opacity(0.65))
                .children(children)
                .into_any_element()
        });

        v_flex()
            .w_full()
            .border_t_1()
            .border_color(p.border)
            .when(is_selected && !read_only_domains, |el| {
                el.bg(p.accent.opacity(if p.is_dark { 0.06 } else { 0.035 }))
            })
            .child(
                h_flex()
                    .w_full()
                    .px_3p5()
                    .py_2p5()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .hover(move |s| s.bg(p.surface_hover))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .id(SharedString::from(format!("cap-dom-chk-{idx}-{}", d.root)))
                                    .when(!read_only_domains, |el| {
                                        el.cursor_pointer().on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                this.capture_toggle_root(
                                                    root_for_check.clone(),
                                                    cx,
                                                );
                                            },
                                        ))
                                    })
                                    .child(render_checkbox_box(d.checked, is_partial, p)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("cap-dom-exp-{idx}-{}", d.root)))
                                    .w(px(22.))
                                    .h(px(22.))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_subtle))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.capture_toggle_expand(root_for_expand.clone(), cx);
                                    }))
                                    .child(spring_disclosure_arrow(
                                        SharedString::from(format!("cap-dom-arr-{}", d.root)),
                                        d.expanded,
                                        px(12.),
                                        p.fg_muted,
                                    )),
                            )
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .flex_1()
                                    .gap(px(2.))
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .flex_wrap()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "cap-dom-lbl-{idx}-{}",
                                                        d.root
                                                    )))
                                                    .text_xs()
                                                    .font_family(mono.clone())
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| s.text_color(p.accent))
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.capture_toggle_expand(
                                                                root_for_title.clone(),
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(d.root.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .py(px(0.5))
                                                    .rounded(px(4.))
                                                    .bg(p.surface_subtle)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .text_size(px(10.))
                                                    .text_color(p.fg_muted)
                                                    .child(format!("{} 子域", d.subdomains.len())),
                                            )
                                            .when(d.newly_appended, |el| {
                                                el.child(
                                                    div()
                                                        .px_1p5()
                                                        .py(px(0.5))
                                                        .rounded(px(4.))
                                                        .bg(p.success.opacity(0.14))
                                                        .text_size(px(10.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.success)
                                                        .child("追加捕获"),
                                                )
                                            })
                                            .when(is_partial, |el| {
                                                el.child(
                                                    div()
                                                        .px_1p5()
                                                        .py(px(0.5))
                                                        .rounded(px(4.))
                                                        .bg(p.accent_soft)
                                                        .text_size(px(10.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.accent)
                                                        .child(format!(
                                                            "已选 {checked_sub_cnt} 个精确子域"
                                                        )),
                                                )
                                            })
                                            .when_some(d.noise_tag.clone(), |el, tag| {
                                                el.child(
                                                    div()
                                                        .px_1p5()
                                                        .py(px(0.5))
                                                        .rounded(px(4.))
                                                        .bg(p.surface_subtle)
                                                        .text_size(px(10.))
                                                        .text_color(p.fg_muted)
                                                        .child(tag),
                                                )
                                            })
                                            .when(d.failed_hits > 0, |el| {
                                                el.child(
                                                    div()
                                                        .px_1p5()
                                                        .py(px(0.5))
                                                        .rounded(px(4.))
                                                        .bg(p.danger.opacity(0.13))
                                                        .text_size(px(10.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.danger)
                                                        .child(format!("失败 {} 次", d.failed_hits)),
                                                )
                                            }),
                                    )
                                    .when_some(d.warning.clone(), |el, warn| {
                                        el.child(
                                            h_flex()
                                                .items_center()
                                                .gap_1()
                                                .text_size(px(11.))
                                                .text_color(p.warning)
                                                .child(
                                                    Icon::new(IconName::TriangleAlert)
                                                        .size(px(11.5)),
                                                )
                                                .child(warn),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .flex_shrink_0()
                            .child(route_badge)
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_family(mono.clone())
                                    .text_color(p.fg_muted)
                                    .child(format!(
                                        "{}次 · {}",
                                        d.hits,
                                        format_bytes(d.total_bytes())
                                    )),
                            )
                            .when(!read_only_domains, |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "cap-dom-kind-{idx}-{}",
                                            d.root
                                        )))
                                        .px_2()
                                        .py(px(2.))
                                        .rounded_md()
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface)
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.fg_secondary)
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.border_color(p.accent).text_color(p.accent)
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.capture_toggle_match_kind(
                                                root_for_kind.clone(),
                                                cx,
                                            );
                                        }))
                                        .child(match d.match_kind {
                                            DomainMatchKind::Suffix => "域名后缀",
                                            DomainMatchKind::Exact => "精确域名",
                                        }),
                                )
                            }),
                    ),
            )
            .children(sub_rows)
            .into_any_element()
    }

    // -------------------------------------------------------------------------
    // Sticky Bottom Assignment Dock + Floating Preview & Exit Picker Overlays
    // -------------------------------------------------------------------------
    fn render_capture_bottom_dock(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let planned = self.capture_planned_rules(cx);
        let exit = self.capture_effective_exit(cx);
        let can_apply = !planned.is_empty() && !self.busy && !self.capture.applying;
        let preview_cnt = planned.len() + usize::from(exit.will_create_group);

        let selection_summary = if planned.is_empty() {
            "请至少勾选 1 个域名或选择整 App".to_string()
        } else if self.capture.mode == CaptureMode::App
            && self.capture.app_route_scope == AppRouteScope::WholeApp
        {
            let name = self
                .capture_selected_app()
                .map(|a| a.display_name.as_str())
                .unwrap_or("App");
            format!("已选：整 App ({name})")
        } else {
            format!("已选 {} 条分流规则", planned.len())
        };

        let apply_label = if self.capture.applying {
            "正在应用…".to_string()
        } else if self.workspace.is_draft_mode {
            format!("保存草稿 ({})", planned.len())
        } else if planned.is_empty() {
            "立即应用".to_string()
        } else {
            format!("立即应用 ({})", planned.len())
        };

        h_flex()
            .id("cap-bottom-dock")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .px_5()
            .py_3()
            .bg(p.surface)
            .border_t_1()
            .border_color(p.border_strong)
            .justify_between()
            .items_center()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child(selection_summary),
                    )
                    .child(
                        h_flex()
                            .id("cap-dock-preview-btn")
                            .test_support()
                            .px_2p5()
                            .py_1p5()
                            .rounded_lg()
                            .border_1()
                            .border_color(if self.capture.preview_open {
                                p.accent
                            } else {
                                p.border_strong
                            })
                            .bg(if self.capture.preview_open {
                                p.accent_soft
                            } else {
                                p.surface_subtle
                            })
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if self.capture.preview_open {
                                p.accent
                            } else {
                                p.fg_secondary
                            })
                            .cursor_pointer()
                            .hover(move |s| s.border_color(p.accent).text_color(p.accent))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.capture.preview_open = !this.capture.preview_open;
                                if this.capture.preview_open {
                                    this.capture.exit_popover_open = false;
                                }
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::FileText).size(px(12.5)))
                            .child(format!("预览变更 ({preview_cnt})"))
                            .child(Icon::new(if self.capture.preview_open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronUp
                            })
                            .size(px(11.5))),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .id("cap-dock-exit-btn")
                            .test_support()
                            .px_3()
                            .py_1p5()
                            .rounded_xl()
                            .border_1()
                            .border_color(if self.capture.exit_popover_open {
                                p.accent
                            } else {
                                p.border_strong
                            })
                            .bg(p.surface_subtle)
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .cursor_pointer()
                            .hover(move |s| s.border_color(p.accent))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.capture.exit_popover_open = !this.capture.exit_popover_open;
                                if this.capture.exit_popover_open {
                                    this.capture.preview_open = false;
                                    this.sync_capture_default_exit(window, cx);
                                }
                                cx.notify();
                            }))
                            .child(color_dot(p.group_color(&exit.policy_name), px(6.5)))
                            .child(div().text_color(p.fg_muted).child("出口:"))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child(exit.display_label),
                            )
                            .when(!exit.sub_badge.is_empty(), |el| {
                                el.child(
                                    div()
                                        .max_w(px(160.))
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(5.))
                                        .bg(p.surface)
                                        .border_1()
                                        .border_color(p.border)
                                        .text_size(px(10.5))
                                        .text_color(p.fg_muted)
                                        .truncate()
                                        .child(exit.sub_badge),
                                )
                            })
                            .child(
                                Icon::new(IconName::ChevronDown)
                                    .size(px(12.))
                                    .text_color(p.fg_muted),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("cap-dock-apply-btn")
                            .test_support()
                            .px_4()
                            .py_2()
                            .rounded_xl()
                            .bg(p.primary_bg())
                            .text_color(p.accent_fg)
                            .shadow(p.accent_shadows())
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(can_apply, |el| {
                                el.cursor_pointer()
                                    .hover(move |s| s.bg(p.primary_bg_hover()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.apply_capture_rules(cx);
                                    }))
                            })
                            .when(!can_apply, |el| el.opacity(0.45))
                            .when(self.capture.applying, |el| {
                                el.child(spinning_icon("cap-apply-spin", px(12.5), p.accent_fg))
                            })
                            .when(!self.capture.applying, |el| {
                                el.child(Icon::new(IconName::Check).size(px(13.)))
                            })
                            .child(apply_label),
                    ),
            )
            .into_any_element()
    }

    fn render_capture_preview_sheet(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let mono = cx.theme().mono_font_family.clone();
        let is_mihomo = Self::services(cx).capabilities.is_mihomo;
        let planned: Vec<PlannedCaptureRule> = self.capture_planned_rules(cx);
        let exit: EffectiveCaptureExit = self.capture_effective_exit(cx);
        let show_extended_opt = !is_mihomo
            && !(self.capture.mode == CaptureMode::App
                && self.capture.app_route_scope == AppRouteScope::WholeApp);

        let group_preview = exit.will_create_group.then(|| {
            let snippet = if is_mihomo {
                if let Some(ref prov) = exit.mihomo_provider_name {
                    format!(
                        "- name: {}\n  type: select\n  use:\n    - {}",
                        exit.policy_name, prov
                    )
                } else {
                    format!(
                        "- name: {}\n  type: select\n  include-all-proxies: true",
                        exit.policy_name
                    )
                }
            } else {
                let src_display = self
                    .capture_subscription_options()
                    .into_iter()
                    .find(|s| Some(&s.group_target) == exit.group_target.as_ref())
                    .map(|s| s.source_display)
                    .unwrap_or_else(|| "订阅源".into());
                format!(
                    "{} = select, policy-path={src_display}",
                    exit.policy_name
                )
            };
            let pin_note = exit
                .pinned_node
                .as_ref()
                .map(|n| format!("并切换至节点：{n}"))
                .unwrap_or_else(|| "走订阅默认节点".into());

            v_flex()
                .w_full()
                .p_3()
                .gap_1()
                .rounded_xl()
                .bg(p.success.opacity(if p.is_dark { 0.14 } else { 0.08 }))
                .border_1()
                .border_color(p.success.opacity(0.32))
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.success)
                        .child("将自动新建订阅策略组（方案 A）")
                        .child(pin_note),
                )
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_size(px(11.5))
                        .text_color(p.fg)
                        .child(snippet),
                )
        });

        let rule_rows: Vec<AnyElement> = planned
            .iter()
            .enumerate()
            .map(|(idx, r)| {
                let kw = if is_mihomo && r.rule_type == RuleType::ProcessName {
                    if r.value.contains('\\') || r.value.contains('/') {
                        "PROCESS-PATH"
                    } else {
                        "PROCESS-NAME"
                    }
                } else {
                    r.rule_type.as_surge_keyword()
                };
                let mut line = if is_mihomo {
                    format!("- {kw},{},{}", r.value, r.policy)
                } else {
                    format!("{kw},{},{}", r.value, r.policy)
                };
                if !is_mihomo && !r.extra_flags.is_empty() {
                    line.push(',');
                    line.push_str(&r.extra_flags);
                }
                if !r.note.is_empty() {
                    line.push_str(" # ");
                    line.push_str(&r.note);
                }
                let tag_label = if r.is_modify {
                    format!(
                        "修改 {}→",
                        r.from_group.as_deref().unwrap_or("")
                    )
                } else {
                    "新增".to_string()
                };
                let tag_col = if r.is_modify { p.warning } else { p.accent };

                h_flex()
                    .id(SharedString::from(format!("cap-prev-rule-{idx}")))
                    .w_full()
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .bg(p.surface_subtle)
                    .border_1()
                    .border_color(p.border)
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .px_1p5()
                            .py(px(0.5))
                            .rounded(px(4.))
                            .bg(tag_col.opacity(0.14))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tag_col)
                            .flex_shrink_0()
                            .child(tag_label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(mono.clone())
                            .text_size(px(11.5))
                            .text_color(p.fg)
                            .truncate()
                            .child(line),
                    )
                    .into_any_element()
            })
            .collect();

        div()
            .id("cap-preview-sheet")
            .test_support()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .bottom(px(62.))
            .left(px(20.))
            .right(px(20.))
            .rounded_2xl()
            .bg(p.floating_bg)
            .border_1()
            .border_color(p.floating_border)
            .shadow(p.floating_shadows())
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .pb_2()
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.fg)
                                    .child(if is_mihomo {
                                        "写入前配置变更预览（mihomo config.yaml）"
                                    } else {
                                        "写入前配置变更预览（Surge 规则文件 + 主配置）"
                                    }),
                            )
                            .child(
                                div()
                                    .id("cap-prev-close")
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .cursor_pointer()
                                    .hover(move |s| s.text_color(p.fg))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.capture.preview_open = false;
                                        cx.notify();
                                    }))
                                    .child("收起"),
                            ),
                    )
                    .children(group_preview)
                    .child(
                        div()
                            .id("cap-prev-rules-scroll")
                            .w_full()
                            .max_h(px(190.))
                            .overflow_y_scrollbar()
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_1p5()
                                    .when(rule_rows.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .py_4()
                                                .text_center()
                                                .text_xs()
                                                .text_color(p.fg_muted)
                                                .child("当前未勾选任何规则"),
                                        )
                                    })
                                    .children(rule_rows),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .pt_2p5()
                            .border_t_1()
                            .border_color(p.border)
                            .justify_between()
                            .items_center()
                            .flex_wrap()
                            .gap_3()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .child("统一备注:"),
                                    )
                                    .child(
                                        div()
                                            .w(px(220.))
                                            .h(px(28.))
                                            .px_2()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .bg(p.surface_subtle)
                                            .flex()
                                            .items_center()
                                            .child(
                                                div().flex_1().child(
                                                    Input::new(&self.capture.note_input)
                                                        .appearance(false),
                                                ),
                                            ),
                                    ),
                            )
                            .when(show_extended_opt, |el| {
                                let on = self.capture.batch_extended_matching;
                                el.child(
                                    h_flex()
                                        .id("cap-prev-ext-matching")
                                        .items_center()
                                        .gap_1p5()
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(p.fg_secondary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.capture.batch_extended_matching =
                                                !this.capture.batch_extended_matching;
                                            cx.notify();
                                        }))
                                        .child(render_checkbox_box(on, false, p))
                                        .child("启用 extended-matching (SNI/Host 兜底)"),
                                )
                            })
                            .when(!show_extended_opt, |el| {
                                el.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.fg_muted)
                                        .child("应用前自动备份，支持 ⌘Z 一键撤销"),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_capture_exit_popover(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let is_sub_tab = self.capture.exit_tab == ExitPickerTab::Subscription;
        let search_q = self
            .capture
            .exit_search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        let subs: Vec<SubscriptionExitOption> = self.capture_subscription_options();

        let body: AnyElement = if is_sub_tab {
            let filtered_subs: Vec<&SubscriptionExitOption> = subs
                .iter()
                .filter(|s| {
                    search_q.is_empty()
                        || s.title.to_ascii_lowercase().contains(&search_q)
                        || s.suggested_group_name
                            .to_ascii_lowercase()
                            .contains(&search_q)
                        || s.default_node.to_ascii_lowercase().contains(&search_q)
                })
                .collect();

            let active_sub_id = match &self.capture.exit_selection {
                CaptureExitSelection::Subscription { resource_id, .. } => Some(resource_id.as_str()),
                _ => None,
            };
            let pinned_node = match &self.capture.exit_selection {
                CaptureExitSelection::Subscription { pinned_node, .. } => pinned_node.clone(),
                _ => None,
            };
            let selected_sub_opt = active_sub_id
                .and_then(|id| subs.iter().find(|s| s.resource_id == id))
                .or_else(|| subs.first());

            if subs.is_empty() {
                v_flex()
                    .w_full()
                    .p_5()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("当前配置未检测到独立节点订阅源"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_center()
                            .text_color(p.fg_muted)
                            .child("若是纯静态 proxies 配置，请直接选择「已有策略组 / 直连」。"),
                    )
                    .child(
                        div()
                            .id("cap-exit-fallback-groups")
                            .px_3()
                            .py_1p5()
                            .rounded_lg()
                            .bg(p.accent_soft)
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.accent)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.capture.exit_tab = ExitPickerTab::Group;
                                cx.notify();
                            }))
                            .child("切换到「已有策略组 / 直连」"),
                    )
                    .into_any_element()
            } else {
                let sub_rows: Vec<AnyElement> = filtered_subs
                    .into_iter()
                    .enumerate()
                    .map(|(idx, opt)| {
                        let is_active = active_sub_id == Some(opt.resource_id.as_str());
                        let res_id = opt.resource_id.clone();
                        let sug_name = opt
                            .existing_group
                            .clone()
                            .unwrap_or_else(|| opt.suggested_group_name.clone());
                        let needs_create = opt.existing_group.is_none();

                        v_flex()
                            .id(SharedString::from(format!("cap-exit-sub-{idx}")))
                            .w_full()
                            .p_2p5()
                            .gap_1p5()
                            .rounded_xl()
                            .border_1()
                            .border_color(if is_active { p.accent } else { p.border })
                            .bg(if is_active {
                                p.accent_soft
                            } else {
                                p.surface_subtle
                            })
                            .cursor_pointer()
                            .hover(move |s| s.border_color(p.accent))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.capture_select_subscription(
                                    res_id.clone(),
                                    sug_name.clone(),
                                    window,
                                    cx,
                                );
                            }))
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
                                                div()
                                                    .w(px(14.))
                                                    .h(px(14.))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(if is_active {
                                                        p.accent
                                                    } else {
                                                        p.border_strong
                                                    })
                                                    .bg(if is_active {
                                                        p.accent
                                                    } else {
                                                        p.surface
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .flex_shrink_0()
                                                    .when(is_active, |el| {
                                                        el.child(
                                                            div()
                                                                .w(px(5.))
                                                                .h(px(5.))
                                                                .rounded_full()
                                                                .bg(p.accent_fg),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .truncate()
                                                    .child(opt.title.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.fg_muted)
                                            .flex_shrink_0()
                                            .child(format!("{} 节点", opt.node_count)),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .pl(px(22.))
                                    .justify_between()
                                    .items_center()
                                    .gap_2()
                                    .child(if let Some(ref eg) = opt.existing_group {
                                        div()
                                            .px_1p5()
                                            .py(px(0.5))
                                            .rounded(px(5.))
                                            .bg(p.success.opacity(0.14))
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.success)
                                            .child(format!("复用已有组「{eg}」"))
                                    } else {
                                        div()
                                            .px_1p5()
                                            .py(px(0.5))
                                            .rounded(px(5.))
                                            .bg(p.info.opacity(0.14))
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.info)
                                            .child(format!(
                                                "自动新建组「{}」",
                                                opt.suggested_group_name
                                            ))
                                    })
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.fg_muted)
                                            .truncate()
                                            .child(opt.default_node.clone()),
                                    ),
                            )
                            .when(is_active && needs_create, |el| {
                                el.child(
                                    h_flex()
                                        .pl(px(22.))
                                        .pt_1()
                                        .items_center()
                                        .gap_2()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.fg_muted)
                                                .flex_shrink_0()
                                                .child("新建组名:"),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .h(px(26.))
                                                .px_2()
                                                .rounded_md()
                                                .border_1()
                                                .border_color(p.border_strong)
                                                .bg(p.surface)
                                                .flex()
                                                .items_center()
                                                .child(
                                                    div().flex_1().child(
                                                        Input::new(
                                                            &self.capture.custom_group_input,
                                                        )
                                                        .appearance(false),
                                                    ),
                                                ),
                                        ),
                                )
                            })
                            .into_any_element()
                    })
                    .collect();

                // Optional collapsible node picker for selected subscription
                let node_drawer = selected_sub_opt.map(|sel| {
                    let is_open = self.capture.exit_node_drawer_open;
                    let nodes_list = is_open.then(|| {
                        let mut n_rows: Vec<AnyElement> = Vec::new();
                        let default_sel = pinned_node.is_none();
                        n_rows.push(
                            h_flex()
                                .id("cap-exit-node-default")
                                .w_full()
                                .px_2p5()
                                .py_1p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(if default_sel { p.accent } else { p.border })
                                .bg(if default_sel {
                                    p.accent_soft
                                } else {
                                    p.surface
                                })
                                .justify_between()
                                .items_center()
                                .text_xs()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.capture_pin_subscription_node(None, cx);
                                }))
                                .child(
                                    div()
                                        .font_weight(if default_sel {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(if default_sel { p.accent } else { p.fg })
                                        .child("跟随订阅默认节点（推荐）"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.fg_muted)
                                        .truncate()
                                        .child(sel.default_node.clone()),
                                )
                                .into_any_element(),
                        );

                        for (n_idx, node_name) in sel.nodes.iter().take(40).enumerate() {
                            let is_sel = pinned_node.as_deref() == Some(node_name.as_str());
                            let n_clone = node_name.clone();
                            let rate = extract_rate_badge(node_name);
                            n_rows.push(
                                h_flex()
                                    .id(SharedString::from(format!("cap-exit-node-{n_idx}")))
                                    .w_full()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if is_sel { p.accent } else { p.border })
                                    .bg(if is_sel { p.accent_soft } else { p.surface })
                                    .justify_between()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .cursor_pointer()
                                    .hover(move |s| s.border_color(p.accent))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.capture_pin_subscription_node(
                                            Some(n_clone.clone()),
                                            cx,
                                        );
                                    }))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_color(if is_sel { p.accent } else { p.fg })
                                            .font_weight(if is_sel {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .child(node_name.clone()),
                                    )
                                    .when_some(rate, |el, (badge, high)| {
                                        el.child(
                                            div()
                                                .px_1p5()
                                                .py(px(0.5))
                                                .rounded(px(4.))
                                                .flex_shrink_0()
                                                .text_size(px(10.))
                                                .bg(if high {
                                                    p.warning.opacity(0.15)
                                                } else {
                                                    p.surface_subtle
                                                })
                                                .text_color(if high {
                                                    p.warning
                                                } else {
                                                    p.fg_muted
                                                })
                                                .child(badge),
                                        )
                                    })
                                    .into_any_element(),
                            );
                        }

                        div()
                            .id("cap-exit-nodes-scroll")
                            .w_full()
                            .max_h(px(136.))
                            .mt_2()
                            .overflow_y_scrollbar()
                            .child(v_flex().w_full().gap_1().children(n_rows))
                    });

                    v_flex()
                        .w_full()
                        .p_2p5()
                        .border_t_1()
                        .border_color(p.border)
                        .bg(p.surface_subtle)
                        .child(
                            h_flex()
                                .id("cap-exit-node-toggle")
                                .w_full()
                                .justify_between()
                                .items_center()
                                .cursor_pointer()
                                .text_xs()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.capture.exit_node_drawer_open =
                                        !this.capture.exit_node_drawer_open;
                                    cx.notify();
                                }))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .text_color(p.fg_secondary)
                                        .child(spring_disclosure_arrow(
                                            "cap-node-drawer-arr",
                                            is_open,
                                            px(11.5),
                                            p.fg_muted,
                                        ))
                                        .child(format!("可选：指定「{}」内的特定节点", sel.title)),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.accent)
                                        .child(if pinned_node.is_some() {
                                            "已指定"
                                        } else {
                                            "默认跟随订阅"
                                        }),
                                ),
                        )
                        .children(nodes_list)
                });

                v_flex()
                    .w_full()
                    .child(
                        div()
                            .id("cap-exit-subs-scroll")
                            .w_full()
                            .max_h(px(230.))
                            .overflow_y_scrollbar()
                            .child(v_flex().w_full().p_2p5().gap_1p5().children(sub_rows)),
                    )
                    .children(node_drawer)
                    .into_any_element()
            }
        } else {
            let active_gid = match &self.capture.exit_selection {
                CaptureExitSelection::Group(gid) => Some(gid.as_str()),
                _ => None,
            };
            let group_rows: Vec<AnyElement> = self
                .workspace
                .groups
                .iter()
                .filter(|g| {
                    search_q.is_empty()
                        || g.label.to_ascii_lowercase().contains(&search_q)
                        || g.selected_node.to_ascii_lowercase().contains(&search_q)
                })
                .enumerate()
                .map(|(idx, g)| {
                    let is_active = active_gid == Some(g.id.as_str());
                    let gid = g.id.clone();
                    let gcol = p.group_color(&g.id);
                    h_flex()
                        .id(SharedString::from(format!("cap-exit-grp-{idx}")))
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_xl()
                        .border_1()
                        .border_color(if is_active { p.accent } else { p.border })
                        .bg(if is_active {
                            p.accent_soft
                        } else {
                            p.surface_subtle
                        })
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .cursor_pointer()
                        .hover(move |s| s.border_color(p.accent))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.capture_select_group(gid.clone(), cx);
                        }))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(color_dot(gcol, px(7.)))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.fg)
                                        .truncate()
                                        .child(g.label.clone()),
                                )
                                .child(
                                    div()
                                        .px_1p5()
                                        .py(px(0.5))
                                        .rounded(px(4.))
                                        .bg(p.surface)
                                        .text_size(px(10.))
                                        .text_color(p.fg_muted)
                                        .child(g.kind.clone()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.fg_muted)
                                .truncate()
                                .child(g.selected_node.clone()),
                        )
                        .into_any_element()
                })
                .collect();

            div()
                .id("cap-exit-grps-scroll")
                .w_full()
                .max_h(px(270.))
                .overflow_y_scrollbar()
                .child(v_flex().w_full().p_2p5().gap_1p5().children(group_rows))
                .into_any_element()
        };

        div()
            .id("cap-exit-popover")
            .test_support()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .bottom(px(62.))
            .right(px(20.))
            .w(px(430.))
            .rounded_2xl()
            .bg(p.floating_bg)
            .border_1()
            .border_color(p.floating_border)
            .shadow(p.floating_shadows())
            .overflow_hidden()
            .child(
                v_flex()
                    .w_full()
                    .child(
                        h_flex()
                            .w_full()
                            .p_2p5()
                            .border_b_1()
                            .border_color(p.border)
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .p(px(2.))
                                    .rounded_lg()
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .id("cap-exit-tab-sub")
                                            .px_2p5()
                                            .py_1()
                                            .rounded_md()
                                            .text_xs()
                                            .cursor_pointer()
                                            .when(is_sub_tab, |el| {
                                                el.bg(p.surface)
                                                    .text_color(p.accent)
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .shadow_xs()
                                            })
                                            .when(!is_sub_tab, |el| el.text_color(p.fg_muted))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.capture.exit_tab = ExitPickerTab::Subscription;
                                                cx.notify();
                                            }))
                                            .child("按订阅选择 (推荐)"),
                                    )
                                    .child(
                                        div()
                                            .id("cap-exit-tab-grp")
                                            .px_2p5()
                                            .py_1()
                                            .rounded_md()
                                            .text_xs()
                                            .cursor_pointer()
                                            .when(!is_sub_tab, |el| {
                                                el.bg(p.surface)
                                                    .text_color(p.accent)
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .shadow_xs()
                                            })
                                            .when(is_sub_tab, |el| el.text_color(p.fg_muted))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.capture.exit_tab = ExitPickerTab::Group;
                                                cx.notify();
                                            }))
                                            .child("已有策略组 / 直连"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("cap-exit-close")
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.accent)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.capture.exit_popover_open = false;
                                        cx.notify();
                                    }))
                                    .child("完成"),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .px_2p5()
                            .py_2()
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                h_flex()
                                    .w_full()
                                    .h(px(30.))
                                    .px_2p5()
                                    .gap_1p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface_subtle)
                                    .items_center()
                                    .child(
                                        Icon::new(IconName::Search)
                                            .size(px(12.5))
                                            .text_color(p.fg_muted),
                                    )
                                    .child(
                                        div().flex_1().child(
                                            Input::new(&self.capture.exit_search_input)
                                                .appearance(false),
                                        ),
                                    ),
                            ),
                    )
                    .child(body),
            )
            .into_any_element()
    }
}

fn render_checkbox_box(checked: bool, partial: bool, p: Palette) -> impl IntoElement {
    div()
        .w(px(16.))
        .h(px(16.))
        .rounded(px(4.5))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .when(checked, |el| {
            el.bg(p.accent).border_color(p.accent).child(
                Icon::new(IconName::Check)
                    .size(px(11.))
                    .text_color(p.accent_fg),
            )
        })
        .when(!checked && partial, |el| {
            el.bg(p.accent_soft)
                .border_color(p.accent)
                .child(div().w(px(7.)).h(px(2.)).rounded_full().bg(p.accent))
        })
        .when(!checked && !partial, |el| {
            el.bg(p.surface).border_color(p.border_strong)
        })
}

fn render_capture_route_badge(
    group: &str,
    source: &str,
    existing_override: Option<&str>,
    p: Palette,
) -> AnyElement {
    if let Some(ovr) = existing_override {
        let gcol = p.group_color(ovr);
        return policy_badge(format!("已有规则 · {ovr}"), gcol, p).into_any_element();
    }
    let (col, text) = if group.eq_ignore_ascii_case("DIRECT") {
        let s = if source.is_empty() {
            "DIRECT".to_string()
        } else {
            format!("DIRECT · {source}")
        };
        (p.warning, s)
    } else if source.eq_ignore_ascii_case("FINAL") {
        (p.violet, format!("{group} · 兜底 FINAL"))
    } else if group.eq_ignore_ascii_case("REJECT") {
        (p.danger, format!("REJECT · {source}"))
    } else {
        let s = if source.is_empty() {
            group.to_string()
        } else {
            format!("{group} · {source}")
        };
        (p.group_color(group), s)
    };

    h_flex()
        .px_2()
        .py(px(1.5))
        .rounded_full()
        .bg(col.opacity(if p.is_dark { 0.15 } else { 0.09 }))
        .border_1()
        .border_color(col.opacity(0.32))
        .items_center()
        .gap_1()
        .flex_shrink_0()
        .child(color_dot(col, px(5.)))
        .child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(col)
                .child(text),
        )
        .into_any_element()
}
