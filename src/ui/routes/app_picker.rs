use super::*;

impl SurgePilotApp {
    pub(super) fn render_compact_app_picker(
        &self,
        filter_raw: &str,
        for_composer: bool,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let q = filter_raw.trim().to_lowercase();
        let apps: Vec<(usize, &InstalledApp)> = self
            .apps_cache.installed
            .iter()
            .enumerate()
            .filter(|(_, app)| {
                q.is_empty()
                    || app.name.to_lowercase().contains(&q)
                    || app.executable.to_lowercase().contains(&q)
                    || app.bundle_path.to_lowercase().contains(&q)
                    || app.bundle_id.to_lowercase().contains(&q)
            })
            .take(40)
            .collect();
        let prefix = if for_composer { "comp-app" } else { "edit-app" };

        let rows: Vec<AnyElement> = apps
            .into_iter()
            .map(|(idx, app)| {
                let path_value = app.bundle_path.clone();
                let exe_value = app.executable.clone();
                h_flex()
                    .w_full()
                    .px_2p5()
                    .py_1p5()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(p.border)
                    .hover(move |s| s.bg(p.surface_hover))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(
                                if let Some(icon) = self.resolve_app_icon(&app.bundle_path) {
                                    img(icon)
                                        .w(px(22.))
                                        .h(px(22.))
                                        .rounded(px(5.))
                                        .flex_shrink_0()
                                        .into_any_element()
                                } else {
                                    div()
                                        .w(px(22.))
                                        .h(px(22.))
                                        .rounded(px(5.))
                                        .bg(p.violet.opacity(0.12))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .child(
                                            Icon::new(IconName::Cpu)
                                                .size(px(11.5))
                                                .text_color(p.violet),
                                        )
                                        .into_any_element()
                                },
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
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
                                            .text_size(px(10.5))
                                            .text_color(p.fg_muted)
                                            .truncate()
                                            .child(app.executable.clone()),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("{prefix}-path-{idx}")))
                                    .px_1p5()
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(p.violet.opacity(0.12))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.violet)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.violet.opacity(0.22)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if for_composer {
                                            this.routes.composer_value_input.update(cx, |inp, cx| {
                                                inp.set_value(path_value.clone(), window, cx)
                                            });
                                        } else {
                                            this.routes.edit_value_input.update(cx, |inp, cx| {
                                                inp.set_value(path_value.clone(), window, cx)
                                            });
                                            this.routes.inspector_app_picker_open = false;
                                        }
                                        cx.notify();
                                    }))
                                    .child("路径"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("{prefix}-exe-{idx}")))
                                    .px_1p5()
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_size(px(10.5))
                                    .text_color(p.fg_secondary)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if for_composer {
                                            this.routes.composer_value_input.update(cx, |inp, cx| {
                                                inp.set_value(exe_value.clone(), window, cx)
                                            });
                                        } else {
                                            this.routes.edit_value_input.update(cx, |inp, cx| {
                                                inp.set_value(exe_value.clone(), window, cx)
                                            });
                                            this.routes.inspector_app_picker_open = false;
                                        }
                                        cx.notify();
                                    }))
                                    .child("进程名"),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        v_flex()
            .w_full()
            .rounded_lg()
            .border_1()
            .border_color(p.border_strong)
            .bg(p.surface)
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .px_2p5()
                    .py_1p5()
                    .bg(p.surface_subtle)
                    .border_b_1()
                    .border_color(p.border)
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_secondary)
                            .child(if self.apps_cache.scanning {
                                "正在扫描本机 App…".to_string()
                            } else {
                                format!("本机 App ({})", self.apps_cache.installed.len())
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("{prefix}-rescan")))
                            .text_size(px(10.5))
                            .text_color(p.accent)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.rescan_apps(cx)))
                            .child("重扫"),
                    ),
            )
            .when(rows.is_empty(), |el| {
                el.child(div().p_3().text_size(px(11.)).text_color(p.fg_muted).child(
                    if self.apps_cache.scanning {
                        if cfg!(target_os = "macos") {
                            "正在读取 /Applications…"
                        } else {
                            "正在扫描已安装应用与运行进程…"
                        }
                    } else {
                        "没有匹配的本机 App"
                    },
                ))
            })
            .when(!rows.is_empty(), |el| {
                el.child(
                    div()
                        .id(SharedString::from(format!("{prefix}-list")))
                        .w_full()
                        .max_h(px(164.))
                        .overflow_y_scrollbar()
                        .child(v_flex().w_full().children(rows)),
                )
            })
    }

    // -------------------------------------------------------------------------
    // On-Demand Service Bundles Drawer (Opened from Toolbar `服务包`)
    // -------------------------------------------------------------------------
}
