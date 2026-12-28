use super::style::{Palette, card, spinning_icon};
use super::*;
use crate::surge::desktop::{self, UpdateInfo};
use std::path::PathBuf;

pub(super) struct AppUpdatePanel {
    pub open: bool,
    pub checking: bool,
    pub busy: bool,
    pub picking_dir: bool,
    pub has_checked: bool,
    pub latest_tag: String,
    pub update_info: Option<UpdateInfo>,
    pub staged_exe: Option<PathBuf>,
    pub staged_version: String,
    pub install_dir_input: Entity<InputState>,
    pub pending_input_value: Option<String>,
    pub note: Option<String>,
    pub error: Option<String>,
}

impl AppUpdatePanel {
    pub fn new(window: &mut Window, cx: &mut Context<SurgePilotApp>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("安装目录，如 D:\\Apps\\Surge Pilot"));
        input.update(cx, |inp, cx| {
            inp.set_value(
                desktop::default_install_dir().to_string_lossy().into_owned(),
                window,
                cx,
            );
        });
        Self {
            open: false,
            checking: false,
            busy: false,
            picking_dir: false,
            has_checked: false,
            latest_tag: String::new(),
            update_info: None,
            staged_exe: None,
            staged_version: String::new(),
            install_dir_input: input,
            pending_input_value: None,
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
        if !cfg!(target_os = "windows") {
            if manual {
                self.app_update_panel.note =
                    Some("macOS 请用 Homebrew 更新".to_string());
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

        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { desktop::fetch_latest_windows_release() });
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

    pub(super) fn install_app_to_custom_dir(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_update_panel.busy || self.app_update_panel.picking_dir {
            return;
        }
        let dir_str = self
            .app_update_panel
            .install_dir_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let target_dir = PathBuf::from(&dir_str);
        if let Err(e) = desktop::validate_install_dir(&target_dir) {
            self.app_update_panel.error = Some(e);
            self.app_update_panel.note = None;
            cx.notify();
            return;
        }
        let same_as_current = desktop::is_running_from_dir(&target_dir);

        self.app_update_panel.busy = true;
        self.app_update_panel.error = None;
        self.app_update_panel.note = None;
        cx.notify();

        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { desktop::install_to_dir(&target_dir) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.app_update_panel.busy = false;
                match res {
                    Ok(target) => {
                        if same_as_current {
                            app.app_update_panel.note = Some("快捷方式已更新".to_string());
                        } else {
                            // Launch from the new location and close current window.
                            match crate::surge::mihomo::http::quiet_command(&target.to_string_lossy())
                                .stdin(std::process::Stdio::null())
                                .stdout(std::process::Stdio::null())
                                .stderr(std::process::Stdio::null())
                                .spawn()
                            {
                                Ok(_) => {
                                    cx.quit();
                                }
                                Err(e) => {
                                    app.app_update_panel.error = Some(format!(
                                        "已安装到 {}，但自动启动失败：{e}（快捷方式已指向新位置）",
                                        target.display()
                                    ));
                                }
                            }
                        }
                    }
                    Err(e) => {
                        app.app_update_panel.error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn browse_install_dir(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.app_update_panel.busy || self.app_update_panel.picking_dir {
            return;
        }
        self.app_update_panel.picking_dir = true;
        self.app_update_panel.error = None;
        cx.notify();

        let initial = {
            let v = self
                .app_update_panel
                .install_dir_input
                .read(cx)
                .value()
                .trim()
                .to_string();
            let p = PathBuf::from(v);
            if p.is_dir() {
                p
            } else {
                desktop::default_install_dir()
            }
        };
        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { desktop::pick_folder_dialog(&initial) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.app_update_panel.picking_dir = false;
                match res {
                    Ok(Some(path)) => {
                        app.app_update_panel.pending_input_value =
                            Some(path.to_string_lossy().into_owned());
                    }
                    Ok(None) => {}
                    Err(e) => {
                        app.app_update_panel.error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn reset_install_dir_default(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let val = desktop::default_install_dir().to_string_lossy().into_owned();
        self.app_update_panel
            .install_dir_input
            .update(cx, |inp, cx| inp.set_value(val, window, cx));
        cx.notify();
    }

    fn open_chosen_install_folder_btn(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let dir_str = self
            .app_update_panel
            .install_dir_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let dir = if dir_str.is_empty() {
            desktop::default_install_dir()
        } else {
            PathBuf::from(dir_str)
        };
        let res = std::fs::create_dir_all(&dir)
            .map_err(|e| e.to_string())
            .and_then(|_| crate::platform::reveal_in_file_manager(&dir));
        if let Err(e) = res {
            self.app_update_panel.error = Some(e);
            cx.notify();
        }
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
        cx.notify();

        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move {
            let root = crate::platform::support_dir().join("updates");
            desktop::download_and_stage(&info, &root)
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.app_update_panel.busy = false;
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
        match desktop::spawn_apply_update(&staged, &ver) {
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
        if let Err(e) = desktop::open_external_url(&url) {
            self.app_update_panel.error = Some(e);
            cx.notify();
        }
    }

    pub(super) fn startup_update_checks(&mut self, cx: &mut Context<Self>) {
        if let Some(msg) = desktop::take_post_update_notice() {
            let is_err = msg.contains("未完成");
            self.set_status(msg, is_err, cx);
        }
        #[cfg(target_os = "windows")]
        {
            if std::env::var_os("GPUI_KIT_DRIVER").is_none()
                && desktop::should_auto_check(desktop::now_unix(), 12 * 3600)
            {
                desktop::mark_update_check_attempt(desktop::now_unix());
                self.check_app_update(false, cx);
            }
        }
    }

    pub(super) fn render_app_update_modal(
        &mut self,
        window: &mut Window,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if !self.app_update_panel.open {
            return None;
        }
        if let Some(val) = self.app_update_panel.pending_input_value.take() {
            self.app_update_panel
                .install_dir_input
                .update(cx, |inp, cx| inp.set_value(val, window, cx));
        }

        let panel = &self.app_update_panel;
        let busy = panel.busy;
        let picking = panel.picking_dir;
        let checking = panel.checking;

        let input_dir = PathBuf::from(panel.install_dir_input.read(cx).value().trim().to_string());
        let default_dir = desktop::default_install_dir();
        let is_default_dir = input_dir
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .eq_ignore_ascii_case(
                default_dir
                    .to_string_lossy()
                    .trim_end_matches(['\\', '/']),
            );
        let runs_from_input_dir = desktop::is_running_from_dir(&input_dir);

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

        // Card 1: Install location & shortcuts (pure controls + compact badges).
        let loc_badge = if runs_from_input_dir {
            pill(p.success.opacity(0.12), p.success, "当前运行目录".to_string())
        } else if is_default_dir {
            pill(p.surface_subtle, p.fg_muted, "默认目录".to_string())
        } else {
            pill(p.accent_soft, p.accent, "自定义目录".to_string())
        };

        let install_btn_label = if busy {
            "安装中…".to_string()
        } else if runs_from_input_dir {
            "创建快捷方式".to_string()
        } else {
            "安装到此目录".to_string()
        };

        let card1 = v_flex()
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
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("安装位置"),
                    )
                    .child(loc_badge),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            h_flex()
                                .w_full()
                                .h_8()
                                .pl_2p5()
                                .pr_2()
                                .items_center()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(p.surface)
                                .child(
                                    div()
                                        .w_full()
                                        .child(Input::new(&panel.install_dir_input).appearance(false)),
                                ),
                        ),
                    )
                    .child(btn(
                        "app-update-browse-dir",
                        if picking { "浏览…" } else { "浏览" }.to_string(),
                        false,
                        !busy && !picking,
                        false,
                        Self::browse_install_dir,
                    ))
                    .when(!is_default_dir, |el| {
                        el.child(
                            div()
                                .id("app-update-reset-dir")
                                .test_support()
                                .px_2()
                                .h_8()
                                .flex()
                                .items_center()
                                .text_xs()
                                .text_color(p.accent)
                                .cursor_pointer()
                                .rounded_md()
                                .hover(move |s| s.bg(p.accent_soft))
                                .on_click(cx.listener(|this, _, window, cx| this.reset_install_dir_default(window, cx)))
                                .child("默认"),
                        )
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(btn(
                        "app-update-open-dir",
                        "打开文件夹".to_string(),
                        false,
                        !busy && !picking,
                        false,
                        Self::open_chosen_install_folder_btn,
                    ))
                    .child(btn(
                        "app-update-install-local",
                        install_btn_label,
                        true,
                        !busy && !picking,
                        busy,
                        Self::install_app_to_custom_dir,
                    )),
            );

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
                el.child(
                    h_flex().w_full().justify_end().child(btn(
                        "app-update-download",
                        if busy { "下载中…" } else { "下载更新" }.to_string(),
                        true,
                        !busy && cfg!(target_os = "windows"),
                        busy,
                        Self::download_staged_update,
                    )),
                )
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
                            .child("安装与更新"),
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
            .child(card1)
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
