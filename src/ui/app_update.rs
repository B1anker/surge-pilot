use super::style::{Palette, card, progress_circle, spinning_icon};
use super::*;
use crate::surge::desktop::{self, DownloadProgress, DownloadStage, UpdateInfo};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub(super) struct AppUpdatePanel {
    pub open: bool,
    pub checking: bool,
    pub busy: bool,
    pub has_checked: bool,
    pub latest_tag: String,
    pub update_info: Option<UpdateInfo>,
    pub download_progress: Option<Arc<Mutex<DownloadProgress>>>,
    pub staged_exe: Option<PathBuf>,
    pub staged_version: String,
    pub note: Option<String>,
    pub error: Option<String>,
}

impl AppUpdatePanel {
    pub fn new(_window: &mut Window, _cx: &mut Context<SurgePilotApp>) -> Self {
        Self {
            open: false,
            checking: false,
            busy: false,
            has_checked: false,
            latest_tag: String::new(),
            update_info: None,
            download_progress: None,
            staged_exe: None,
            staged_version: String::new(),
            note: None,
            error: None,
        }
    }
}

impl SurgePilotApp {
    pub(super) fn open_app_update_modal(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.app_update_panel.open = true;
        self.app_update_panel.error = None;
        self.import_panel.open = false;
        self.export_panel.open = false;
        self.mihomo_core_panel.open = false;
        self.group_source_modal = None;
        if !self.app_update_panel.has_checked
            && !self.app_update_panel.checking
            && self.app_update_panel.update_info.is_none()
        {
            self.check_app_update(true, cx);
        }
        cx.notify();
    }

    pub(super) fn close_app_update_modal(&mut self, cx: &mut Context<Self>) {
        if self.app_update_panel.busy {
            return;
        }
        self.app_update_panel.open = false;
        cx.notify();
    }

    fn close_app_update_modal_btn(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.close_app_update_modal(cx);
    }

    fn check_app_update_btn(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.check_app_update(true, cx);
    }

    pub(super) fn check_app_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.app_update_panel.checking {
            return;
        }
        if !Self::services(cx).capabilities.supports_in_app_update {
            if manual {
                self.app_update_panel.note =
                    Some("当前系统暂不支持应用内自动更新".to_string());
            }
            cx.notify();
            return;
        }
        self.app_update_panel.checking = true;
        if manual {
            self.app_update_panel.error = None;
            self.app_update_panel.note = None;
        }
        cx.notify();

        let updater = Self::services(cx).updater;
        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { updater.fetch_latest_release() });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.app_update_panel.checking = false;
                app.app_update_panel.has_checked = true;
                match res {
                    Ok(info) => {
                        app.app_update_panel.latest_tag = info.tag.clone();
                        if desktop::version_is_newer(&info.tag, APP_VERSION) {
                            app.app_update_panel.staged_exe = None;
                            app.app_update_panel.staged_version.clear();
                            app.app_update_panel.note = None;
                            app.app_update_panel.update_info = Some(info);
                        } else {
                            app.app_update_panel.update_info = None;
                            app.app_update_panel.staged_exe = None;
                            app.app_update_panel.staged_version.clear();
                            app.app_update_panel.note = None;
                        }
                    }
                    Err(e) => {
                        if manual {
                            app.app_update_panel.note = None;
                            app.app_update_panel.error = Some(format!("检查更新失败：{e}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn download_staged_update(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_update_panel.busy {
            return;
        }
        let Some(info) = self.app_update_panel.update_info.clone() else {
            self.app_update_panel.error = Some("请先点击「检查更新」".into());
            cx.notify();
            return;
        };
        self.app_update_panel.busy = true;
        self.app_update_panel.error = None;
        self.app_update_panel.note = None;
        let progress = Arc::new(Mutex::new(DownloadProgress {
            downloaded_bytes: 0,
            total_bytes: info.asset_size,
            stage: DownloadStage::Downloading,
        }));
        self.app_update_panel.download_progress = Some(progress.clone());
        cx.notify();

        let updater = Self::services(cx).updater;
        let bg = cx.background_executor().clone();
        let bg_poll = bg.clone();
        let progress_worker = progress.clone();
        let task = bg.spawn(async move {
            let root = crate::platform::support_dir().join("updates");
            updater.download_and_stage(&info, &root, &progress_worker)
        });
        cx.spawn(async move |this, cx| {
            loop {
                bg_poll.timer(Duration::from_millis(100)).await;
                let keep_polling = this
                    .update(cx, |app, cx| {
                        if app.app_update_panel.busy
                            && app.app_update_panel.download_progress.is_some()
                        {
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_polling {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.app_update_panel.busy = false;
                app.app_update_panel.download_progress = None;
                match res {
                    Ok(exe) => {
                        let ver = app
                            .app_update_panel
                            .update_info
                            .as_ref()
                            .map(|i| i.version.clone())
                            .unwrap_or_default();
                        app.app_update_panel.staged_version = ver;
                        app.app_update_panel.staged_exe = Some(exe);
                        app.app_update_panel.note = None;
                    }
                    Err(e) => {
                        app.app_update_panel.error = Some(format!("下载更新包失败：{e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn apply_staged_update_and_restart(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_update_panel.busy {
            return;
        }
        let Some(staged) = self.app_update_panel.staged_exe.clone() else {
            return;
        };
        let ver = self.app_update_panel.staged_version.clone();
        let updater = Self::services(cx).updater;
        match updater.spawn_apply_update(&staged, &ver) {
            Ok(()) => {
                self.app_update_panel.busy = true;
                cx.notify();
                cx.quit();
            }
            Err(e) => {
                let mut st = desktop::read_update_state();
                st.pending_version.clear();
                st.previous_version.clear();
                desktop::write_update_state(&st);
                self.app_update_panel.error = Some(e);
                self.app_update_panel.note = None;
                cx.notify();
            }
        }
    }

    pub(super) fn open_release_page(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let url = self
            .app_update_panel
            .update_info
            .as_ref()
            .map(|i| i.html_url.clone())
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| "https://github.com/B1anker/surge-pilot/releases".to_string());
        let updater = Self::services(cx).updater;
        if let Err(e) = updater.open_external_url(&url) {
            self.app_update_panel.error = Some(e);
            cx.notify();
        }
    }

    pub(super) fn startup_update_checks(&mut self, cx: &mut Context<Self>) {
        let services = Self::services(cx);
        if let Some(msg) = services.updater.take_post_update_notice() {
            let is_err = msg.contains("未完成");
            self.set_status(msg, is_err, cx);
        }
        if services.capabilities.supports_in_app_update
            && std::env::var_os("GPUI_KIT_DRIVER").is_none()
            && services
                .updater
                .should_auto_check(desktop::now_unix(), 12 * 3600)
        {
            services.updater.mark_check_attempt(desktop::now_unix());
            self.check_app_update(false, cx);
        }
    }

    pub(super) fn render_app_update_modal(
        &mut self,
        _window: &mut Window,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if !self.app_update_panel.open {
            return None;
        }

        let panel = &self.app_update_panel;
        let busy = panel.busy;
        let checking = panel.checking;

        let pill = |bg: Hsla, fg: Hsla, text: String| {
            div()
                .px_2()
                .py_0p5()
                .rounded_md()
                .bg(bg)
                .text_size(px(10.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .flex_shrink_0()
                .child(text)
        };

        let btn = |id: &'static str,
                   label: String,
                   primary: bool,
                   enabled: bool,
                   loading: bool,
                   handler: fn(&mut Self, &mut Window, &mut Context<Self>)|
         -> gpui_kit::AnyElement {
            if primary {
                h_flex()
                    .id(id)
                    .test_support()
                    .px_3p5()
                    .h_8()
                    .rounded_lg()
                    .bg(if enabled {
                        p.primary_bg()
                    } else {
                        p.surface_subtle.into()
                    })
                    .text_color(if enabled { p.accent_fg } else { p.fg_muted })
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex_shrink_0()
                    .when(enabled, |el| {
                        el.shadow(p.accent_shadows())
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.primary_bg_hover()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                handler(this, window, cx);
                            }))
                    })
                    .when(loading, |el| {
                        el.child(spinning_icon(id, px(11.), p.fg_muted))
                    })
                    .child(label)
                    .into_any_element()
            } else {
                h_flex()
                    .id(id)
                    .test_support()
                    .px_3()
                    .h_8()
                    .rounded_lg()
                    .border_1()
                    .border_color(p.border_strong)
                    .bg(p.surface)
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .text_xs()
                    .text_color(if enabled { p.fg_secondary } else { p.fg_muted })
                    .flex_shrink_0()
                    .when(enabled, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                handler(this, window, cx);
                            }))
                    })
                    .when(loading, |el| {
                        el.child(spinning_icon(id, px(11.), p.accent))
                    })
                    .child(label)
                    .into_any_element()
            }
        };

        // Card 2: Version update row (version + status badge + action buttons).
        let version_badge = if checking {
            pill(p.accent_soft, p.accent, "检查中…".to_string())
        } else if panel.staged_exe.is_some() {
            pill(p.success.opacity(0.12), p.success, "更新已就绪".to_string())
        } else if panel.update_info.is_some() {
            pill(
                p.accent_soft,
                p.accent,
                format!(
                    "新版本 {}",
                    panel
                        .update_info
                        .as_ref()
                        .map(|i| i.tag.clone())
                        .unwrap_or_default()
                ),
            )
        } else if panel.has_checked {
            pill(p.success.opacity(0.12), p.success, "已是最新".to_string())
        } else {
            pill(p.surface_subtle, p.fg_muted, "未检查".to_string())
        };

        let card2 = v_flex()
            .w_full()
            .p_3p5()
            .gap_2p5()
            .rounded_xl()
            .bg(p.surface_subtle)
            .border_1()
            .border_color(p.border_strong)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child("版本更新"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_secondary)
                                    .child(format!("v{APP_VERSION}")),
                            )
                            .child(version_badge),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .when(panel.update_info.is_some(), |el| {
                                el.child(btn(
                                    "app-update-open-release",
                                    "详情".to_string(),
                                    false,
                                    !busy,
                                    false,
                                    Self::open_release_page,
                                ))
                            })
                            .child(btn(
                                "app-update-check",
                                if checking { "检查中" } else { "检查更新" }.to_string(),
                                false,
                                !checking && !busy,
                                false,
                                Self::check_app_update_btn,
                            )),
                    ),
            )
            .when(panel.staged_exe.is_some(), |el| {
                el.child(
                    h_flex().w_full().justify_end().child(btn(
                        "app-update-apply-restart",
                        format!("重启更新到 v{}", panel.staged_version),
                        true,
                        !busy,
                        false,
                        Self::apply_staged_update_and_restart,
                    )),
                )
            })
            .when(panel.staged_exe.is_none() && panel.update_info.is_some(), |el| {
                if busy {
                    let prog = panel
                        .download_progress
                        .as_ref()
                        .and_then(|arc| arc.lock().ok().map(|g| g.clone()))
                        .unwrap_or_default();
                    let frac = prog.fraction();
                    let pct = (frac * 100.0).round() as u32;
                    let fmt_mb = |bytes: u64| format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0));
                    let (stage_label, size_label) = match prog.stage {
                        DownloadStage::Downloading => {
                            let sz = if prog.total_bytes > 0 {
                                format!(
                                    "{} / {}",
                                    fmt_mb(prog.downloaded_bytes),
                                    fmt_mb(prog.total_bytes)
                                )
                            } else if prog.downloaded_bytes > 0 {
                                fmt_mb(prog.downloaded_bytes)
                            } else {
                                "正在连接下载服务器…".to_string()
                            };
                            ("正在下载更新…", sz)
                        }
                        DownloadStage::Verifying => ("正在校验更新包…", "SHA-256 完整性验证".to_string()),
                        DownloadStage::Extracting => ("正在解压更新包…", "准备新版本应用".to_string()),
                    };
                    el.child(
                        h_flex()
                            .w_full()
                            .pt_1()
                            .items_center()
                            .justify_end()
                            .gap_2p5()
                            .child(
                                v_flex()
                                    .items_end()
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg)
                                            .child(stage_label),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(p.fg_muted)
                                            .child(size_label),
                                    ),
                            )
                            .child(
                                div()
                                    .relative()
                                    .w(px(34.))
                                    .h(px(34.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(progress_circle(
                                        px(34.),
                                        px(3.),
                                        frac,
                                        p.border_strong,
                                        p.accent,
                                    ))
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.accent)
                                            .child(format!("{pct}%")),
                                    ),
                            ),
                    )
                } else {
                    let can_update = Self::services(cx).capabilities.supports_in_app_update;
                    el.child(
                        h_flex().w_full().justify_end().child(btn(
                            "app-update-download",
                            "下载更新".to_string(),
                            true,
                            can_update,
                            false,
                            Self::download_staged_update,
                        )),
                    )
                }
            });

        let modal = card(p)
            .w(px(580.))
            .max_w_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_2p5()
            .shadow(vec![BoxShadow {
                color: p.shadow_strong,
                offset: point(px(0.), px(12.)),
                blur_radius: px(32.),
                spread_radius: px(0.),
                inset: false,
            }])
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("检查更新"),
                    )
                    .child(
                        div()
                            .id("app-update-modal-close")
                            .test_support()
                            .p_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover))
                            .on_click(cx.listener(|this, _, _, cx| this.close_app_update_modal(cx)))
                            .child(Icon::new(IconName::Close).size(px(14.)).text_color(p.fg_muted)),
                    ),
            )
            .child(card2)
            .when_some(panel.note.clone(), |el, note| {
                el.child(
                    div()
                        .id("app-update-note")
                        .test_support()
                        .w_full()
                        .px_3()
                        .py_1p5()
                        .rounded_lg()
                        .bg(p.success.opacity(0.1))
                        .text_xs()
                        .text_color(p.success)
                        .child(note),
                )
            })
            .when_some(panel.error.clone(), |el, err| {
                el.child(
                    div()
                        .id("app-update-error")
                        .test_support()
                        .w_full()
                        .px_3()
                        .py_1p5()
                        .rounded_lg()
                        .bg(p.danger.opacity(0.11))
                        .border_1()
                        .border_color(p.danger.opacity(0.32))
                        .text_xs()
                        .text_color(p.danger)
                        .whitespace_normal()
                        .child(err),
                )
            })
            .child(
                h_flex().w_full().justify_end().child(btn(
                    "app-update-footer-close",
                    "关闭".to_string(),
                    false,
                    !busy,
                    false,
                    Self::close_app_update_modal_btn,
                )),
            );

        Some(
            div()
                .id("app-update-modal-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .bg(hsla(0.0, 0.0, 0.0, if p.is_dark { 0.56 } else { 0.28 }))
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.close_app_update_modal(cx)),
                )
                .child(modal)
                .into_any_element(),
        )
    }
}
