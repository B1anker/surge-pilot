use super::components::{modal_backdrop, modal_card, notice_banner, status_pill};
use super::style::{Palette, color_dot, progress_circle, spinning_icon};
use super::{APP_ICON_PNG, APP_VERSION, SurgePilotApp};
use crate::core::AppServices;
use crate::surge::desktop::{self, DownloadProgress, DownloadStage, UpdateInfo};
use gpui_kit::component::{ActiveTheme, Icon, IconName, h_flex, v_flex};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
enum NoteLine {
    Heading(String),
    Bullet { lead: Option<String>, text: String },
    Paragraph(String),
}

fn clean_inline_md(s: &str) -> String {
    s.replace("**", "").replace('`', "").trim().to_string()
}

fn parse_release_notes(raw: &str) -> Vec<NoteLine> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(h) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("## "))
            .or_else(|| trimmed.strip_prefix("# "))
        {
            let title = clean_inline_md(h);
            if !title.is_empty() {
                out.push(NoteLine::Heading(title));
            }
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let rest = rest.trim();
            if let Some(after_open) = rest.strip_prefix("**") {
                if let Some((bold, tail)) = after_open.split_once("**") {
                    let tail = tail
                        .trim_start_matches([':', '：'])
                        .trim();
                    out.push(NoteLine::Bullet {
                        lead: Some(clean_inline_md(bold)),
                        text: clean_inline_md(tail),
                    });
                    continue;
                }
            }
            out.push(NoteLine::Bullet {
                lead: None,
                text: clean_inline_md(rest),
            });
            continue;
        }
        let cleaned = clean_inline_md(trimmed);
        if !cleaned.is_empty() {
            out.push(NoteLine::Paragraph(cleaned));
        }
    }
    out
}

fn format_bytes_mb(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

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
    app_icon: Arc<Image>,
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
            app_icon: Arc::new(Image::from_bytes(ImageFormat::Png, APP_ICON_PNG.to_vec())),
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
        let mono = cx.theme().mono_font_family.clone();
        let busy = self.busy;
        let checking = self.checking;
        let services = Self::services(cx);
        let can_update = services.capabilities.supports_in_app_update;

        let btn = |id: &'static str,
                   label: String,
                   icon: Option<IconName>,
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
                        el.child(spinning_icon(id, px(12.), p.accent_fg))
                    })
                    .when(!loading, |el| {
                        el.when_some(icon, |el, ic| {
                            el.child(Icon::new(ic).size(px(12.5)))
                        })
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
                    .gap_1p5()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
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
                        el.child(spinning_icon(id, px(11.5), p.accent))
                    })
                    .when(!loading, |el| {
                        el.when_some(icon, |el, ic| {
                            el.child(Icon::new(ic).size(px(12.)))
                        })
                    })
                    .child(label)
                    .into_any_element()
            }
        };

        // --- 1. Hero Header (App Icon + Title + Version Diff + Status Pill) ---
        let (hero_title, badge_bg, badge_fg, badge_text) = if checking {
            (
                "正在检查更新…".to_string(),
                p.accent_soft,
                p.accent,
                "连接 GitHub".to_string(),
            )
        } else if self.staged_exe.is_some() {
            (
                format!("v{} 已准备就绪", self.staged_version),
                p.success.opacity(if p.is_dark { 0.18 } else { 0.12 }),
                p.success,
                "等待重启".to_string(),
            )
        } else if let Some(ref info) = self.update_info {
            (
                format!("发现新版本 {}", info.tag),
                p.accent_soft,
                p.accent,
                if busy { "更新中" } else { "可更新" }.to_string(),
            )
        } else if self.has_checked {
            (
                "Surge Pilot 已是最新版本".to_string(),
                p.success.opacity(if p.is_dark { 0.18 } else { 0.12 }),
                p.success,
                "最新".to_string(),
            )
        } else {
            (
                "检查软件更新".to_string(),
                p.surface_subtle,
                p.fg_muted,
                "未检查".to_string(),
            )
        };

        let meta_row: AnyElement = if let Some(ref info) = self.update_info {
            let size_text = format_bytes_mb(info.asset_size);
            h_flex()
                .items_center()
                .flex_wrap()
                .gap_1p5()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .font_family(mono.clone())
                        .text_size(px(11.5))
                        .child(div().text_color(p.fg_muted).child(format!("v{APP_VERSION}")))
                        .child(Icon::new(IconName::ArrowRight).size(px(10.5)).text_color(p.fg_muted))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.accent)
                                .child(info.tag.clone()),
                        ),
                )
                .when(!info.published_at.is_empty(), |el| {
                    el.child(div().text_size(px(11.)).text_color(p.fg_muted).child("·"))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.fg_muted)
                                .child(info.published_at.clone()),
                        )
                })
                .when(!size_text.is_empty(), |el| {
                    el.child(div().text_size(px(11.)).text_color(p.fg_muted).child("·"))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_family(mono.clone())
                                .text_color(p.fg_muted)
                                .child(size_text),
                        )
                })
                .when(info.sha256.is_some(), |el| {
                    el.child(
                        h_flex()
                            .ml_0p5()
                            .px_1p5()
                            .py(px(1.))
                            .rounded_full()
                            .bg(p.success.opacity(if p.is_dark { 0.16 } else { 0.10 }))
                            .items_center()
                            .gap_1()
                            .child(
                                Icon::new(IconName::Check)
                                    .size(px(9.5))
                                    .text_color(p.success),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.success)
                                    .child("SHA-256"),
                            ),
                    )
                })
                .into_any_element()
        } else {
            let platform_label = if cfg!(target_os = "macos") {
                "macOS Apple Silicon"
            } else if cfg!(target_os = "windows") {
                "Windows x64"
            } else {
                "Desktop"
            };
            h_flex()
                .items_center()
                .gap_1p5()
                .text_size(px(11.5))
                .text_color(p.fg_muted)
                .child(
                    div()
                        .font_family(mono.clone())
                        .child(format!("当前版本 v{APP_VERSION}")),
                )
                .child(div().child("·"))
                .child(div().child(platform_label))
                .into_any_element()
        };

        let hero_header = h_flex()
            .w_full()
            .items_start()
            .justify_between()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .w(px(46.))
                            .h(px(46.))
                            .rounded(px(12.))
                            .overflow_hidden()
                            .bg(p.surface_subtle)
                            .border_1()
                            .border_color(p.border)
                            .shadow(vec![BoxShadow {
                                color: p.shadow_color,
                                offset: point(px(0.), px(2.)),
                                blur_radius: px(8.),
                                spread_radius: px(0.),
                                inset: false,
                            }])
                            .flex_shrink_0()
                            .child(
                                img(self.app_icon.clone())
                                    .w(px(46.))
                                    .h(px(46.))
                                    .object_fit(ObjectFit::Cover),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(hero_title),
                                    )
                                    .child(status_pill(badge_bg, badge_fg, badge_text)),
                            )
                            .child(meta_row),
                    ),
            )
            .child(
                div()
                    .id("app-update-modal-close")
                    .test_support()
                    .w(px(26.))
                    .h(px(26.))
                    .rounded_lg()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .text_color(p.fg_muted)
                    .when(!busy, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                            .on_click(cx.listener(|this, _, _, cx| this.close_modal(cx)))
                    })
                    .child(Icon::new(IconName::Close).size(px(13.5))),
            );

        // --- 2. Main Body Card (Adaptive by State) ---
        let body_section: AnyElement = if checking {
            h_flex()
                .w_full()
                .px_4()
                .py_5()
                .rounded_xl()
                .bg(p.surface_subtle)
                .border_1()
                .border_color(p.border)
                .items_center()
                .justify_center()
                .gap_2p5()
                .child(spinning_icon("app-update-checking-spin", px(15.), p.accent))
                .child(
                    div()
                        .text_xs()
                        .text_color(p.fg_secondary)
                        .child("正在从 GitHub Releases 获取最新版本信息…"),
                )
                .into_any_element()
        } else if self.staged_exe.is_some() {
            h_flex()
                .w_full()
                .p_3p5()
                .rounded_xl()
                .bg(p.success.opacity(if p.is_dark { 0.13 } else { 0.08 }))
                .border_1()
                .border_color(p.success.opacity(0.3))
                .items_start()
                .gap_2p5()
                .child(
                    div()
                        .pt(px(1.))
                        .flex_shrink_0()
                        .child(Icon::new(IconName::CircleCheck).size(px(16.)).text_color(p.success)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.fg)
                                .child(format!("新版本 v{} 已下载并完成校验", self.staged_version)),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(p.fg_secondary)
                                .whitespace_normal()
                                .child("点击下方「立即重启更新」自动替换应用并重启，代理内核与当前规则配置不受影响。"),
                        ),
                )
                .into_any_element()
        } else if let Some(ref info) = self.update_info {
            let mut content = v_flex().w_full().gap_2p5();

            // 2a. Download Progress Panel (when downloading / verifying / extracting)
            if busy {
                let prog = self
                    .download_progress
                    .as_ref()
                    .and_then(|arc| arc.lock().ok().map(|g| g.clone()))
                    .unwrap_or_default();
                let frac = prog.fraction();
                let pct = (frac * 100.0).round() as u32;
                let (stage_idx, stage_title, stage_sub) = match prog.stage {
                    DownloadStage::Downloading => {
                        let sub = if prog.total_bytes > 0 {
                            format!(
                                "{} / {} · {}",
                                format_bytes_mb(prog.downloaded_bytes),
                                format_bytes_mb(prog.total_bytes),
                                info.asset_name
                            )
                        } else if prog.downloaded_bytes > 0 {
                            format!(
                                "已下载 {} · {}",
                                format_bytes_mb(prog.downloaded_bytes),
                                info.asset_name
                            )
                        } else {
                            format!("正在连接下载服务器… · {}", info.asset_name)
                        };
                        (0usize, "正在下载更新包…", sub)
                    }
                    DownloadStage::Verifying => (
                        1usize,
                        "正在校验安装包完整性…",
                        "比对文件大小与 SHA-256 摘要".to_string(),
                    ),
                    DownloadStage::Extracting => (
                        2usize,
                        "正在解压并准备新版本…",
                        if cfg!(target_os = "macos") {
                            "校验 Mach-O 签名并暂存 Surge Pilot.app".to_string()
                        } else {
                            "校验可执行文件并准备热替换".to_string()
                        },
                    ),
                };

                let step_chip = |idx: usize, label: &'static str| {
                    let done = idx < stage_idx;
                    let active = idx == stage_idx;
                    let col = if done {
                        p.success
                    } else if active {
                        p.accent
                    } else {
                        p.fg_muted
                    };
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(if done {
                            Icon::new(IconName::Check)
                                .size(px(10.))
                                .text_color(p.success)
                                .into_any_element()
                        } else {
                            color_dot(col, px(5.5)).into_any_element()
                        })
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(col)
                                .child(label),
                        )
                };

                content = content.child(
                    h_flex()
                        .w_full()
                        .p_3p5()
                        .rounded_xl()
                        .bg(p.accent_soft.opacity(if p.is_dark { 0.45 } else { 0.55 }))
                        .border_1()
                        .border_color(p.accent.opacity(0.28))
                        .items_center()
                        .gap_3p5()
                        .child(
                            div()
                                .relative()
                                .w(px(46.))
                                .h(px(46.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(progress_circle(
                                    px(46.),
                                    px(3.5),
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
                                        .font_family(mono.clone())
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.accent)
                                        .child(format!("{pct}%")),
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1p5()
                                .child(
                                    v_flex()
                                        .gap(px(2.))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child(stage_title),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.fg_secondary)
                                                .truncate()
                                                .child(stage_sub),
                                        ),
                                )
                                // Slim linear bar complementing the circle ring
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(4.))
                                        .rounded_full()
                                        .bg(p.surface)
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(frac.clamp(0.02, 1.0)))
                                                .rounded_full()
                                                .bg(p.accent),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_3()
                                        .child(step_chip(0, "下载"))
                                        .child(step_chip(1, "校验"))
                                        .child(step_chip(2, "准备")),
                                ),
                        ),
                );
            }

            // 2b. Release Notes Card (What's New)
            let parsed_notes = parse_release_notes(&info.body);
            if !parsed_notes.is_empty() {
                let note_rows: Vec<AnyElement> = parsed_notes
                    .into_iter()
                    .map(|line| match line {
                        NoteLine::Heading(h) => div()
                            .pt_1()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child(h)
                            .into_any_element(),
                        NoteLine::Bullet { lead, text } => h_flex()
                            .w_full()
                            .items_start()
                            .gap_2()
                            .child(div().pt(px(5.5)).child(color_dot(p.accent, px(4.5))))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .line_height(px(17.))
                                    .text_color(p.fg_secondary)
                                    .whitespace_normal()
                                    .child(if let Some(lead) = lead {
                                        if text.is_empty() {
                                            lead
                                        } else {
                                            format!("{lead}：{text}")
                                        }
                                    } else {
                                        text
                                    }),
                            )
                            .into_any_element(),
                        NoteLine::Paragraph(text) => div()
                            .w_full()
                            .text_size(px(11.5))
                            .line_height(px(17.))
                            .text_color(p.fg_secondary)
                            .whitespace_normal()
                            .child(text)
                            .into_any_element(),
                    })
                    .collect();

                content = content.child(
                    v_flex()
                        .w_full()
                        .rounded_xl()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .overflow_hidden()
                        .child(
                            h_flex()
                                .w_full()
                                .px_3()
                                .py_2()
                                .border_b_1()
                                .border_color(p.border)
                                .items_center()
                                .justify_between()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Icon::new(IconName::FileText)
                                                .size(px(12.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg_secondary)
                                                .child("更新说明"),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .font_family(mono.clone())
                                        .text_color(p.fg_muted)
                                        .truncate()
                                        .child(info.asset_name.clone()),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .max_h(px(if busy { 124. } else { 184. }))
                                .overflow_y_scrollbar()
                                .child(
                                    v_flex()
                                        .w_full()
                                        .px_3()
                                        .py_2p5()
                                        .gap_1p5()
                                        .children(note_rows),
                                ),
                        ),
                );
            } else if !busy {
                content = content.child(
                    h_flex()
                        .w_full()
                        .px_3p5()
                        .py_3()
                        .rounded_xl()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    Icon::new(IconName::HardDrive)
                                        .size(px(13.5))
                                        .text_color(p.fg_muted),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(mono.clone())
                                        .text_color(p.fg_secondary)
                                        .truncate()
                                        .child(info.asset_name.clone()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.fg_muted)
                                .flex_shrink_0()
                                .child("点击「更新日志」查看完整变更"),
                        ),
                );
            }

            content.into_any_element()
        } else if self.has_checked {
            h_flex()
                .w_full()
                .p_3p5()
                .rounded_xl()
                .bg(p.surface_subtle)
                .border_1()
                .border_color(p.border)
                .items_center()
                .gap_3()
                .child(
                    div()
                        .w(px(32.))
                        .h(px(32.))
                        .rounded_full()
                        .bg(p.success.opacity(if p.is_dark { 0.16 } else { 0.11 }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(
                            Icon::new(IconName::CircleCheck)
                                .size(px(16.))
                                .text_color(p.success),
                        ),
                )
                .child(
                    v_flex()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.fg)
                                .child(format!("你正在使用最新版本 v{APP_VERSION}")),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.fg_muted)
                                .child("应用每 12 小时自动后台检查一次，也可随时手动重新检查。"),
                        ),
                )
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .p_3p5()
                .rounded_xl()
                .bg(p.surface_subtle)
                .border_1()
                .border_color(p.border)
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .child("点击下方「检查更新」获取 GitHub Releases 最新版本。"),
                )
                .into_any_element()
        };

        // --- 3. Unified Footer Action Bar (Left Secondary Link / Right Primary CTA) ---
        let left_link = h_flex()
            .id("app-update-open-release")
            .test_support()
            .px_2()
            .h_8()
            .rounded_lg()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(if !busy { p.fg_secondary } else { p.fg_muted })
            .when(!busy, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.bg(p.surface_hover).text_color(p.accent))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_release_page(window, cx);
                    }))
            })
            .child(Icon::new(IconName::ExternalLink).size(px(12.)))
            .child(if self.update_info.is_some() {
                "在 GitHub 查看"
            } else {
                "发布历史"
            });

        let mut right_actions = h_flex().items_center().gap_2();
        if self.staged_exe.is_some() {
            right_actions = right_actions
                .child(btn(
                    "app-update-footer-close",
                    "稍后重启".to_string(),
                    None,
                    false,
                    !busy,
                    false,
                    Self::close_modal_btn,
                ))
                .child(btn(
                    "app-update-apply-restart",
                    format!("立即重启更新到 v{}", self.staged_version),
                    Some(IconName::RefreshCw),
                    true,
                    !busy,
                    false,
                    Self::apply_staged_update_and_restart,
                ));
        } else if self.update_info.is_some() {
            right_actions = right_actions
                .child(btn(
                    "app-update-check",
                    if checking { "检查中" } else { "重新检查" }.to_string(),
                    Some(IconName::RefreshCw),
                    false,
                    !checking && !busy,
                    checking,
                    Self::check_update_btn,
                ))
                .child(btn(
                    "app-update-footer-close",
                    "稍后提醒".to_string(),
                    None,
                    false,
                    !busy,
                    false,
                    Self::close_modal_btn,
                ));
            if !busy {
                right_actions = right_actions.child(btn(
                    "app-update-download",
                    "立即下载更新".to_string(),
                    Some(IconName::ArrowRight),
                    true,
                    can_update,
                    false,
                    Self::download_staged_update,
                ));
            }
        } else {
            right_actions = right_actions
                .child(btn(
                    "app-update-footer-close",
                    "关闭".to_string(),
                    None,
                    false,
                    !busy,
                    false,
                    Self::close_modal_btn,
                ))
                .child(btn(
                    "app-update-check",
                    if checking { "检查中…" } else { "检查更新" }.to_string(),
                    Some(IconName::RefreshCw),
                    true,
                    !checking && !busy,
                    checking,
                    Self::check_update_btn,
                ));
        }

        let footer = h_flex()
            .w_full()
            .pt_3()
            .mt_0p5()
            .border_t_1()
            .border_color(p.border)
            .items_center()
            .justify_between()
            .gap_2()
            .child(left_link)
            .child(right_actions);

        let modal = modal_card(px(500.), p)
            .p_5()
            .gap_3p5()
            .child(hero_header)
            .child(body_section)
            .when_some(self.note.clone(), |el, note| {
                el.child(notice_banner("app-update-note", note, false, p))
            })
            .when_some(self.error.clone(), |el, err| {
                el.child(notice_banner("app-update-error", err, true, p))
            })
            .child(footer);

        modal_backdrop("app-update-modal-backdrop", p)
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
        self.groups.source_modal = None;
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
    use super::{NoteLine, parse_release_notes};
    use crate::surge::desktop::{DownloadProgress, DownloadStage};

    #[test]
    fn parses_release_notes_headings_bullets_and_paragraphs() {
        let md = "\
Surge Pilot v0.3.13 introduces cleaner UI.\n\
\n\
### Highlights\n\
- **In-app updater**: now shows `release notes` and progress.\n\
- Plain bullet item\n\
";
        let parsed = parse_release_notes(md);
        assert_eq!(
            parsed,
            vec![
                NoteLine::Paragraph("Surge Pilot v0.3.13 introduces cleaner UI.".into()),
                NoteLine::Heading("Highlights".into()),
                NoteLine::Bullet {
                    lead: Some("In-app updater".into()),
                    text: "now shows release notes and progress.".into(),
                },
                NoteLine::Bullet {
                    lead: None,
                    text: "Plain bullet item".into(),
                },
            ]
        );
    }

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
