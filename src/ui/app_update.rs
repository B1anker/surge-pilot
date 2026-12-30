use super::style::{Palette, card, progress_circle, spinning_icon};
use super::{APP_VERSION, SurgePilotApp};
use crate::core::AppServices;
use crate::surge::desktop::{self, DownloadProgress, DownloadStage, UpdateInfo};
use gpui_kit::component::{ActiveTheme, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug)]
pub(super) enum AppUpdateEvent {
    Status { message: String, is_error: bool },
    StateChanged,
}

/// Self-contained GPUI Entity for in-app update checking, download progress, and restart.
///
/// Consumes `AppServices` via GPUI `Global` DI and emits `AppUpdateEvent` back to
/// `SurgePilotApp` so 100ms download-ring ticks only re-render this modal.
pub(super) struct AppUpdateModal {
    open: bool,
    checking: bool,
    busy: bool,
    has_checked: bool,
    latest_tag: String,
    update_info: Option<UpdateInfo>,
    download_progress: Option<Arc<Mutex<DownloadProgress>>>,
    staged_exe: Option<PathBuf>,
    staged_version: String,
    note: Option<String>,
    error: Option<String>,
}

impl EventEmitter<AppUpdateEvent> for AppUpdateModal {}

impl AppUpdateModal {
    pub fn new(_cx: &mut Context<Self>) -> Self {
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

    fn services(cx: &App) -> AppServices {
        cx.try_global::<AppServices>()
            .cloned()
            .unwrap_or_else(AppServices::live)
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn has_update(&self) -> bool {
        self.update_info.is_some()
    }

    pub fn is_checking(&self) -> bool {
        self.checking
    }

    pub fn latest_tag(&self) -> &str {
        &self.latest_tag
    }

    pub fn open_modal(&mut self, cx: &mut Context<Self>) {
        self.open = true;
        self.error = None;
        if !self.has_checked && !self.checking && self.update_info.is_none() {
            self.check_update(true, cx);
        }
        cx.emit(AppUpdateEvent::StateChanged);
        cx.notify();
    }

    pub fn close_modal(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.open {
            self.open = false;
            cx.emit(AppUpdateEvent::StateChanged);
            cx.notify();
        }
    }

    pub fn force_hide(&mut self, cx: &mut Context<Self>) {
        if self.open && !self.busy {
            self.open = false;
            cx.notify();
        }
    }

    fn close_modal_btn(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.close_modal(cx);
    }

    fn check_update_btn(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.check_update(true, cx);
    }

    pub fn check_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        let services = Self::services(cx);
        if !services.capabilities.supports_in_app_update {
            if manual {
                self.note = Some("当前系统暂不支持应用内自动更新".to_string());
            }
            cx.notify();
            return;
        }
        self.checking = true;
        if manual {
            self.error = None;
            self.note = None;
        }
        cx.emit(AppUpdateEvent::StateChanged);
        cx.notify();

        let updater = services.updater;
        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { updater.fetch_latest_release() });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |modal, cx| {
                modal.checking = false;
                modal.has_checked = true;
                match res {
                    Ok(info) => {
                        modal.latest_tag = info.tag.clone();
                        if desktop::version_is_newer(&info.tag, APP_VERSION) {
                            modal.staged_exe = None;
                            modal.staged_version.clear();
                            modal.note = None;
                            modal.update_info = Some(info);
                        } else {
                            modal.update_info = None;
                            modal.staged_exe = None;
                            modal.staged_version.clear();
                            modal.note = None;
                        }
                    }
                    Err(e) => {
                        if manual {
                            modal.note = None;
                            modal.error = Some(format!("检查更新失败：{e}"));
                        }
                    }
                }
                cx.emit(AppUpdateEvent::StateChanged);
                cx.notify();
            });
        })
        .detach();
    }

    fn download_staged_update(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(info) = self.update_info.clone() else {
            self.error = Some("请先点击「检查更新」".into());
            cx.notify();
            return;
        };
        self.busy = true;
        self.error = None;
        self.note = None;
        let progress = Arc::new(Mutex::new(DownloadProgress {
            downloaded_bytes: 0,
            total_bytes: info.asset_size,
            stage: DownloadStage::Downloading,
        }));
        self.download_progress = Some(progress.clone());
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
                    .update(cx, |modal, cx| {
                        if modal.busy && modal.download_progress.is_some() {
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
            let _ = this.update(cx, |modal, cx| {
                modal.busy = false;
                modal.download_progress = None;
                match res {
                    Ok(exe) => {
                        let ver = modal
                            .update_info
                            .as_ref()
                            .map(|i| i.version.clone())
                            .unwrap_or_default();
                        modal.staged_version = ver;
                        modal.staged_exe = Some(exe);
                        modal.note = None;
                    }
                    Err(e) => {
                        modal.error = Some(format!("下载更新包失败：{e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_staged_update_and_restart(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(staged) = self.staged_exe.clone() else {
            return;
        };
        let ver = self.staged_version.clone();
        let updater = Self::services(cx).updater;
        match updater.spawn_apply_update(&staged, &ver) {
            Ok(()) => {
                self.busy = true;
                cx.notify();
                cx.quit();
            }
            Err(e) => {
                let mut st = desktop::read_update_state();
                st.pending_version.clear();
                st.previous_version.clear();
                desktop::write_update_state(&st);
                self.error = Some(e);
                self.note = None;
                cx.notify();
            }
        }
    }

    fn open_release_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let url = self
            .update_info
            .as_ref()
            .map(|i| i.html_url.clone())
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| "https://github.com/B1anker/surge-pilot/releases".to_string());
        let updater = Self::services(cx).updater;
        if let Err(e) = updater.open_external_url(&url) {
            self.error = Some(e);
            cx.notify();
        }
    }

    pub fn run_startup_checks(&mut self, cx: &mut Context<Self>) {
        let services = Self::services(cx);
        if let Some(msg) = services.updater.take_post_update_notice() {
            let is_error = msg.contains("未完成");
            cx.emit(AppUpdateEvent::Status {
                message: msg,
                is_error,
            });
        }
        if services.capabilities.supports_in_app_update
            && std::env::var_os("GPUI_KIT_DRIVER").is_none()
            && services
                .updater
                .should_auto_check(desktop::now_unix(), 12 * 3600)
        {
            services.updater.mark_check_attempt(desktop::now_unix());
            self.check_update(false, cx);
        }
    }
}

impl Render for AppUpdateModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }

        let p = Palette::for_mode(cx.theme().mode.is_dark());
        let busy = self.busy;
        let checking = self.checking;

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

        let version_badge = if checking {
            pill(p.accent_soft, p.accent, "检查中…".to_string())
        } else if self.staged_exe.is_some() {
            pill(p.success.opacity(0.12), p.success, "更新已就绪".to_string())
        } else if self.update_info.is_some() {
            pill(
                p.accent_soft,
                p.accent,
                format!(
                    "新版本 {}",
                    self.update_info
                        .as_ref()
                        .map(|i| i.tag.clone())
                        .unwrap_or_default()
                ),
            )
        } else if self.has_checked {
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
                            .when(self.update_info.is_some(), |el| {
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
                                Self::check_update_btn,
                            )),
                    ),
            )
            .when(self.staged_exe.is_some(), |el| {
                el.child(
                    h_flex().w_full().justify_end().child(btn(
                        "app-update-apply-restart",
                        format!("重启更新到 v{}", self.staged_version),
                        true,
                        !busy,
                        false,
                        Self::apply_staged_update_and_restart,
                    )),
                )
            })
            .when(self.staged_exe.is_none() && self.update_info.is_some(), |el| {
                if busy {
                    let prog = self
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
                            .on_click(cx.listener(|this, _, _, cx| this.close_modal(cx)))
                            .child(Icon::new(IconName::Close).size(px(14.)).text_color(p.fg_muted)),
                    ),
            )
            .child(card2)
            .when_some(self.note.clone(), |el, note| {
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
            .when_some(self.error.clone(), |el, err| {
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
                    Self::close_modal_btn,
                )),
            );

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
                cx.listener(|this, _, _, cx| this.close_modal(cx)),
            )
            .child(modal)
            .into_any_element()
    }
}

impl SurgePilotApp {
    pub(super) fn open_app_update_modal(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.import_panel.open = false;
        self.export_panel.open = false;
        self.mihomo_core_panel.open = false;
        self.group_source_modal = None;
        self.app_update_modal.update(cx, |m, cx| m.open_modal(cx));
        cx.notify();
    }

    pub(super) fn close_app_update_modal(&mut self, cx: &mut Context<Self>) {
        self.app_update_modal.update(cx, |m, cx| m.close_modal(cx));
        cx.notify();
    }

    pub(super) fn startup_update_checks(&mut self, cx: &mut Context<Self>) {
        self.app_update_modal
            .update(cx, |m, cx| m.run_startup_checks(cx));
    }
}

#[cfg(test)]
mod tests {
    use crate::surge::desktop::{DownloadProgress, DownloadStage};

    #[test]
    fn download_progress_fraction_tracks_bytes_and_post_download_stages() {
        let mut prog = DownloadProgress {
            downloaded_bytes: 0,
            total_bytes: 1000,
            stage: DownloadStage::Downloading,
        };
        assert_eq!(prog.fraction(), 0.0);

        prog.downloaded_bytes = 500;
        assert!((prog.fraction() - 0.5).abs() < 0.001);

        prog.downloaded_bytes = 1200;
        assert_eq!(prog.fraction(), 1.0);

        prog.downloaded_bytes = 0;
        prog.stage = DownloadStage::Verifying;
        assert_eq!(prog.fraction(), 1.0);

        prog.stage = DownloadStage::Extracting;
        assert_eq!(prog.fraction(), 1.0);
    }
}
