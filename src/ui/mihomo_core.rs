use super::style::{Palette, card, spinning_icon};
use super::*;
use crate::surge::mihomo::{self, MihomoSettings, autostart, core};

pub(super) struct MihomoCorePanel {
    pub open: bool,
    pub busy: bool,
    pub autostart_enabled: bool,
    pub core_input: Entity<InputState>,
    pub api_input: Entity<InputState>,
    pub secret_input: Entity<InputState>,
    pub dir_input: Entity<InputState>,
    pub file_input: Entity<InputState>,
    pub note: Option<String>,
    pub error: Option<String>,
}

impl MihomoCorePanel {
    pub fn new(window: &mut Window, cx: &mut Context<SurgePilotApp>) -> Self {
        Self {
            open: false,
            busy: false,
            autostart_enabled: autostart::is_tun_autostart_enabled(),
            core_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder("留空自动查找 mihomo.exe（PATH / winget）")
            }),
            api_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder("http://127.0.0.1:9090")
            }),
            secret_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder("独立内核默认留空")
            }),
            dir_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder("配置目录（默认 %APPDATA%\\Surge Pilot\\mihomo）")
            }),
            file_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder("config.yaml")
            }),
            note: None,
            error: None,
        }
    }
}

impl SurgePilotApp {
    pub(super) fn open_mihomo_core_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = mihomo::load_settings();
        let core_val = if s.core_path.trim().is_empty() {
            core::find_core_binary()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            s.core_path.clone()
        };
        self.mihomo_core_panel.core_input.update(cx, |inp, cx| {
            inp.set_value(core_val, window, cx)
        });
        self.mihomo_core_panel.api_input.update(cx, |inp, cx| {
            inp.set_value(s.api_url.clone(), window, cx)
        });
        self.mihomo_core_panel.secret_input.update(cx, |inp, cx| {
            inp.set_value(s.secret.clone(), window, cx)
        });
        self.mihomo_core_panel.dir_input.update(cx, |inp, cx| {
            inp.set_value(s.config_dir.clone(), window, cx)
        });
        self.mihomo_core_panel.file_input.update(cx, |inp, cx| {
            inp.set_value(s.config_file.clone(), window, cx)
        });
        self.mihomo_core_panel.open = true;
        self.mihomo_core_panel.busy = false;
        self.mihomo_core_panel.autostart_enabled = autostart::is_tun_autostart_enabled();
        self.mihomo_core_panel.note = None;
        self.mihomo_core_panel.error = None;
        self.import_panel.open = false;
        self.export_panel.open = false;
        cx.notify();
    }

    pub(super) fn close_mihomo_core_modal(&mut self, cx: &mut Context<Self>) {
        if self.mihomo_core_panel.busy {
            return;
        }
        self.mihomo_core_panel.open = false;
        cx.notify();
    }

    fn mihomo_settings_from_inputs(&self, cx: &App) -> MihomoSettings {
        let mut s = mihomo::load_settings();
        s.prefer_mihomo = true;
        s.core_path = self
            .mihomo_core_panel
            .core_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let api = self.mihomo_core_panel.api_input.read(cx).value().trim().to_string();
        s.api_url = if api.is_empty() {
            "http://127.0.0.1:9090".to_string()
        } else {
            api
        };
        s.secret = self
            .mihomo_core_panel
            .secret_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        s.config_dir = self
            .mihomo_core_panel
            .dir_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if s.config_dir.is_empty() {
            s.config_dir = mihomo::default_mihomo_config_dir()
                .to_string_lossy()
                .into_owned();
        }
        let file = self
            .mihomo_core_panel
            .file_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        s.config_file = if file.is_empty() { "config.yaml".into() } else { file };
        s
    }

    fn refresh_workspace_after_mihomo_action(&mut self) {
        let ws = SurgeWorkspace::load();
        self.saved = ws.clone();
        self.workspace = ws;
        self.rebuild_render_caches();
        self.dns.reload_from_disk();
    }

    pub(super) fn save_mihomo_core_settings_only(&mut self, cx: &mut Context<Self>) {
        let s = self.mihomo_settings_from_inputs(cx);
        match mihomo::save_settings(&s) {
            Ok(()) => {
                self.mihomo_core_panel.error = None;
                self.mihomo_core_panel.note = Some(format!(
                    "设置已保存 · 配置目录 {} · 目标文件 {}",
                    s.config_dir_path().display(),
                    s.config_path().display()
                ));
                self.set_status("mihomo 内核设置已保存", false, cx);
            }
            Err(e) => {
                self.mihomo_core_panel.error = Some(format!("保存设置失败: {e}"));
            }
        }
        cx.notify();
    }

    pub(super) fn test_mihomo_core_connection(&mut self, cx: &mut Context<Self>) {
        if self.mihomo_core_panel.busy {
            return;
        }
        let s = self.mihomo_settings_from_inputs(cx);
        if let Err(e) = mihomo::save_settings(&s) {
            self.mihomo_core_panel.error = Some(format!("保存设置失败: {e}"));
            cx.notify();
            return;
        }
        self.mihomo_core_panel.busy = true;
        self.mihomo_core_panel.error = None;
        self.mihomo_core_panel.note = Some("正在连接 External Controller…".into());
        cx.notify();

        let api_url = s.api_url.clone();
        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { mihomo::check_version_with(&s) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.mihomo_core_panel.busy = false;
                match res {
                    Ok(ver) => {
                        app.mihomo_core_panel.note = Some(format!(
                            "连接成功（{api_url}）：mihomo 版本 {ver}"
                        ));
                        app.mihomo_core_panel.error = None;
                        app.set_status(format!("已连接 mihomo 内核 {ver}"), false, cx);
                    }
                    Err(e) => {
                        app.mihomo_core_panel.error = Some(format!(
                            "连接 {api_url} 失败：{e}\n如尚未启动独立内核，可点击下方「启动 / 重启独立内核」。"
                        ));
                        app.mihomo_core_panel.note = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn start_or_restart_mihomo_core(&mut self, cx: &mut Context<Self>) {
        if self.mihomo_core_panel.busy {
            return;
        }
        let s = self.mihomo_settings_from_inputs(cx);
        if let Err(e) = mihomo::save_settings(&s) {
            self.mihomo_core_panel.error = Some(format!("保存设置失败: {e}"));
            cx.notify();
            return;
        }
        self.mihomo_core_panel.busy = true;
        self.mihomo_core_panel.error = None;
        self.mihomo_core_panel.note = Some(
            "正在启动独立 mihomo 内核（若无内核将自动下载官方版本；开启 TUN 时可能弹出一次管理员授权）…"
                .into(),
        );
        cx.notify();

        let config_path = s.config_path();
        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { core::restart_independent_core(&config_path) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.mihomo_core_panel.busy = false;
                match res {
                    Ok(msg) => {
                        app.mihomo_core_panel.note = Some(format!("{msg} · API {}", mihomo::load_settings().api_url));
                        app.mihomo_core_panel.error = None;
                        app.refresh_workspace_after_mihomo_action();
                        app.set_status("独立 mihomo 内核已启动并就绪", false, cx);
                    }
                    Err(e) => {
                        app.mihomo_core_panel.error = Some(e.clone());
                        app.mihomo_core_panel.note = None;
                        app.set_status("启动独立 mihomo 内核失败，请查看面板日志提示", true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn stop_mihomo_core(&mut self, cx: &mut Context<Self>) {
        if self.mihomo_core_panel.busy {
            return;
        }
        let dir = mihomo::load_settings().config_dir_path();
        self.mihomo_core_panel.busy = true;
        self.mihomo_core_panel.error = None;
        cx.notify();

        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { core::stop_independent_core(&dir) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.mihomo_core_panel.busy = false;
                match res {
                    Ok(msg) => {
                        app.mihomo_core_panel.note = Some(msg);
                        app.set_status("已发送停止指令（仅针对 Surge Pilot 托管的独立内核）", false, cx);
                    }
                    Err(e) => {
                        app.mihomo_core_panel.error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn download_mihomo_core_now(&mut self, cx: &mut Context<Self>) {
        if self.mihomo_core_panel.busy {
            return;
        }
        let s = self.mihomo_settings_from_inputs(cx);
        if let Err(e) = mihomo::save_settings(&s) {
            self.mihomo_core_panel.error = Some(format!("保存设置失败: {e}"));
            cx.notify();
            return;
        }
        self.mihomo_core_panel.busy = true;
        self.mihomo_core_panel.error = None;
        self.mihomo_core_panel.note = Some("正在从 MetaCubeX 官方 Release 下载最新 mihomo 内核…".into());
        cx.notify();

        let dir = s.config_dir_path();
        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { core::download_official_core(&dir) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.mihomo_core_panel.busy = false;
                match res {
                    Ok(path) => {
                        app.mihomo_core_panel.note =
                            Some(format!("内核下载完成并已设为当前内核：{}", path.display()));
                        app.mihomo_core_panel.error = None;
                        app.set_status("mihomo 内核已就绪", false, cx);
                    }
                    Err(e) => {
                        app.mihomo_core_panel.error = Some(e.clone());
                        app.mihomo_core_panel.note = None;
                        app.set_status("下载 mihomo 内核失败", true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_mihomo_autostart(&mut self, cx: &mut Context<Self>) {
        if self.mihomo_core_panel.busy {
            return;
        }
        let s = self.mihomo_settings_from_inputs(cx);
        if let Err(e) = mihomo::save_settings(&s) {
            self.mihomo_core_panel.error = Some(format!("保存设置失败: {e}"));
            cx.notify();
            return;
        }
        let enable = !self.mihomo_core_panel.autostart_enabled;
        self.mihomo_core_panel.busy = true;
        self.mihomo_core_panel.error = None;
        self.mihomo_core_panel.note = Some(if enable {
            "正在开启开机自启（需要管理员权限，请在 UAC 弹窗点「是」）…".into()
        } else {
            "正在关闭开机自启…".into()
        });
        cx.notify();

        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move {
            let core_path = match core::find_core_binary() {
                Some(p) => p,
                None if enable => core::download_official_core(&s.config_dir_path())?,
                None => return Err("未找到 mihomo 内核路径".to_string()),
            };
            let config_path = s.config_path();
            if enable {
                let dir = s.config_dir_path();
                let _ = std::fs::create_dir_all(&dir);
                let existing = std::fs::read_to_string(&config_path)
                    .map_err(|e| format!("读取配置失败（请先生成或导入配置）: {e}"))?;
                let updated = autostart::set_tun_enabled_in_yaml(&existing, true);
                if updated != existing {
                    let bak = dir.join("config.yaml.before-autostart.bak");
                    if !bak.exists() {
                        let _ = std::fs::write(&bak, &existing);
                    }
                    std::fs::write(&config_path, &updated)
                        .map_err(|e| format!("写入配置开启 TUN 失败: {e}"))?;
                }
            }
            autostart::set_tun_autostart(enable, &core_path, &s.config_dir_path(), &config_path)
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.mihomo_core_panel.busy = false;
                app.mihomo_core_panel.autostart_enabled = autostart::is_tun_autostart_enabled();
                match res {
                    Ok(msg) => {
                        app.mihomo_core_panel.note = Some(format!(
                            "{msg}。开机自启独立于 Surge Pilot，关闭本软件也会照常运行。"
                        ));
                        app.mihomo_core_panel.error = None;
                        app.set_status("mihomo 开机自启设置已更新", false, cx);
                    }
                    Err(e) => {
                        app.mihomo_core_panel.error = Some(e);
                        app.mihomo_core_panel.note = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_mihomo_config_folder(&mut self, cx: &mut Context<Self>) {
        let dir = std::path::PathBuf::from(
            self.mihomo_core_panel.dir_input.read(cx).value().trim(),
        );
        let dir = if dir.as_os_str().is_empty() {
            mihomo::load_settings().config_dir_path()
        } else {
            dir
        };
        let _ = std::fs::create_dir_all(&dir);
        match crate::platform::reveal_in_file_manager(&dir) {
            Ok(()) => {}
            Err(e) => {
                self.mihomo_core_panel.error = Some(e);
                cx.notify();
            }
        }
    }

    pub(super) fn render_mihomo_core_modal(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if !self.mihomo_core_panel.open {
            return None;
        }
        let panel = &self.mihomo_core_panel;
        let current_cfg = mihomo::load_settings().config_path();
        let core_found = core::find_core_binary();

        let field = |label: &str, hint: String, input: &Entity<InputState>| -> gpui_kit::AnyElement {
            v_flex()
                .w_full()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.fg)
                        .child(label.to_string()),
                )
                .child(
                    h_flex()
                        .w_full()
                        .pl_2p5()
                        .pr_2()
                        .py_1p5()
                        .rounded_lg()
                        .border_1()
                        .border_color(p.border_strong)
                        .bg(p.surface_subtle)
                        .child(
                            div()
                                .w_full()
                                .child(Input::new(input).appearance(false)),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .whitespace_normal()
                        .child(hint),
                )
                .into_any_element()
        };

        let secondary_btn = |id: &'static str,
                             label: &'static str,
                             handler: fn(&mut Self, &mut Context<Self>)|
         -> gpui_kit::AnyElement {
            h_flex()
                .id(id)
                .test_support()
                .px_3()
                .py_1p5()
                .rounded_lg()
                .border_1()
                .border_color(p.border_strong)
                .bg(p.surface)
                .items_center()
                .gap_1()
                .text_xs()
                .text_color(p.fg_secondary)
                .when(!panel.busy, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                        .on_click(cx.listener(move |this, _, _, cx| handler(this, cx)))
                })
                .child(label)
                .into_any_element()
        };

        let modal = card(p)
            .w(px(660.))
            .max_w_full()
            .max_h(px(900.))
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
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
                    .items_start()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child("mihomo 独立内核设置与托管"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .child("Surge Pilot 使用独立目录托管 mihomo，不依赖也不修改 FlClash 配置"),
                            ),
                    )
                    .child(
                        div()
                            .id("mihomo-core-modal-close")
                            .test_support()
                            .p_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover))
                            .on_click(cx.listener(|this, _, _, cx| this.close_mihomo_core_modal(cx)))
                            .child(Icon::new(IconName::Close).size(px(14.)).text_color(p.fg_muted)),
                    ),
            )
            .child(
                h_flex()
                    .id("mihomo-core-autostart-toggle")
                    .test_support()
                    .w_full()
                    .px_3p5()
                    .py_2p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(if panel.autostart_enabled {
                        p.accent.opacity(0.45)
                    } else {
                        p.border_strong
                    })
                    .bg(if panel.autostart_enabled {
                        p.accent_soft
                    } else {
                        p.surface_subtle
                    })
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .when(!panel.busy, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.border_color(p.accent))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_mihomo_autostart(cx);
                            }))
                    })
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child("开机自启 mihomo（含 TUN，最高权限免 UAC）"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .whitespace_normal()
                                    .child("按本机内核与配置路径注册任务计划；登录后自动后台运行，不打开本应用也不受影响。"),
                            ),
                    )
                    .child(
                        h_flex()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(if panel.autostart_enabled {
                                p.accent
                            } else {
                                p.surface
                            })
                            .border_1()
                            .border_color(if panel.autostart_enabled {
                                p.accent
                            } else {
                                p.border_strong
                            })
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(if panel.autostart_enabled {
                                p.accent_fg
                            } else {
                                p.fg_secondary
                            })
                            .child(if panel.autostart_enabled { "已开启" } else { "未开启" }),
                    ),
            )
            .child(
                div()
                    .id("mihomo-core-modal-body")
                    .test_support()
                    .w_full()
                    .max_h(px(520.))
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_3()
                            .child(field(
                                "mihomo 内核可执行文件路径",
                                if let Some(found) = &core_found {
                                    format!("已探测到：{}", found.display())
                                } else {
                                    "未自动探测到 mihomo.exe：可点下方「下载内核」获取官方版本，或执行 winget install --id MetaCubeX.Mihomo".to_string()
                                },
                                &panel.core_input,
                            ))
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_start()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(field(
                                                "External Controller API 地址",
                                                "默认 127.0.0.1:9090，需与配置一致".to_string(),
                                                &panel.api_input,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(field(
                                                "API 密钥（secret）",
                                                "独立托管默认留空，导入 YAML 自动沿用".to_string(),
                                                &panel.secret_input,
                                            )),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_start()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(field(
                                                "配置目录（config_dir）",
                                                "策略与规则缓存写入此目录".to_string(),
                                                &panel.dir_input,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w(px(200.))
                                            .flex_shrink_0()
                                            .child(field(
                                                "配置文件名",
                                                "当前文件名".to_string(),
                                                &panel.file_input,
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .whitespace_normal()
                                    .child(format!("当前生效目标：{}", current_cfg.display())),
                            ),
                    ),
            )
            .when_some(panel.note.clone(), |el, note| {
                el.child(
                    div()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(p.success.opacity(0.1))
                        .border_1()
                        .border_color(p.success.opacity(0.3))
                        .text_xs()
                        .text_color(p.success)
                        .whitespace_normal()
                        .child(note),
                )
            })
            .when_some(panel.error.clone(), |el, err| {
                el.child(
                    div()
                        .id("mihomo-core-error")
                        .test_support()
                        .w_full()
                        .max_h(px(160.))
                        .overflow_y_scrollbar()
                        .px_3()
                        .py_2()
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
                v_flex()
                    .w_full()
                    .pt_1()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(secondary_btn(
                                        "mihomo-core-test",
                                        "保存并测试连接",
                                        Self::test_mihomo_core_connection,
                                    ))
                                    .child(secondary_btn(
                                        "mihomo-core-save",
                                        "仅保存设置",
                                        Self::save_mihomo_core_settings_only,
                                    )),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(secondary_btn(
                                        "mihomo-core-download",
                                        "下载内核",
                                        Self::download_mihomo_core_now,
                                    ))
                                    .child(secondary_btn(
                                        "mihomo-core-open-dir",
                                        "打开目录",
                                        Self::open_mihomo_config_folder,
                                    )),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(secondary_btn(
                                "mihomo-core-stop",
                                "停止托管内核",
                                Self::stop_mihomo_core,
                            ))
                            .child(
                                h_flex()
                                    .id("mihomo-core-start")
                                    .test_support()
                                    .px_3p5()
                                    .py_1p5()
                                    .rounded_lg()
                                    .bg(if panel.busy { p.surface_subtle.into() } else { p.primary_bg() })
                                    .text_color(if panel.busy { p.fg_muted } else { p.accent_fg })
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .when(!panel.busy, |el| {
                                        el.shadow(p.accent_shadows())
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(p.primary_bg_hover()))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.start_or_restart_mihomo_core(cx);
                                            }))
                                    })
                                    .when(panel.busy, |el| {
                                        el.child(spinning_icon("mihomo-core-spin", px(12.), p.fg_muted))
                                    })
                                    .child("启动 / 重启独立内核"),
                            ),
                    ),
            );

        Some(
            div()
                .id("mihomo-core-modal-backdrop")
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
                    cx.listener(|this, _, _, cx| this.close_mihomo_core_modal(cx)),
                )
                .child(modal)
                .into_any_element(),
        )
    }
}
