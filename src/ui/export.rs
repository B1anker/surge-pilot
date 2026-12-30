use super::style::{Palette, card, spinning_icon};
use super::*;
use crate::surge::mihomo::import::{
    MihomoImportPlan, apply_mihomo_import, inspect_mihomo_import, inspect_mihomo_import_profile,
};
use crate::surge::{
    ExportOptions, ExportPlan, ImportPlan, build_export_plan, default_export_filename,
    export_bundle_to_path, format_bytes, import_bundle_to_live, inspect_import_bundle,
};
use std::collections::HashSet;
use std::path::PathBuf;

pub(super) struct Panel {
    pub open: bool,
    pub opts: ExportOptions,
    pub exporting: bool,
    pub plan: ExportPlan,
}

impl Panel {
    pub fn new() -> Self {
        Self {
            open: false,
            opts: ExportOptions::default(),
            exporting: false,
            plan: ExportPlan::default(),
        }
    }
}

pub(super) struct MihomoDoneBanner {
    pub headline: String,
    pub meta_lines: Vec<String>,
    pub notes: Vec<String>,
}

pub(super) struct ImportPanel {
    pub open: bool,
    pub loading: bool,
    pub importing: bool,
    pub switching_profile: bool,
    pub plan: Option<ImportPlan>,
    pub mihomo_plan: Option<MihomoImportPlan>,
    pub mihomo_done: Option<MihomoDoneBanner>,
    pub selected: HashSet<String>,
    pub error: Option<String>,
}

impl ImportPanel {
    pub fn new() -> Self {
        Self {
            open: false,
            loading: false,
            importing: false,
            switching_profile: false,
            plan: None,
            mihomo_plan: None,
            mihomo_done: None,
            selected: HashSet::new(),
            error: None,
        }
    }
}

fn default_export_dir() -> PathBuf {
    let home = crate::platform::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let downloads = home.join("Downloads");
    if downloads.is_dir() { downloads } else { home }
}

impl SurgePilotApp {
    pub(super) fn open_export_modal(&mut self, cx: &mut Context<Self>) {
        self.import_panel.open = false;
        self.export_panel.plan = build_export_plan(&self.workspace.active_profile_name);
        self.export_panel.exporting = false;
        self.export_panel.open = true;
        cx.notify();
    }

    pub(super) fn close_export_modal(&mut self, cx: &mut Context<Self>) {
        if self.export_panel.exporting {
            return;
        }
        self.export_panel.open = false;
        cx.notify();
    }

    pub(super) fn close_import_modal(&mut self, cx: &mut Context<Self>) {
        if self.import_panel.importing || self.import_panel.loading || self.import_panel.switching_profile {
            return;
        }
        self.import_panel.open = false;
        self.import_panel.error = None;
        self.import_panel.mihomo_plan = None;
        self.import_panel.mihomo_done = None;
        cx.notify();
    }

    pub(super) fn start_import_picker(&mut self, cx: &mut Context<Self>) {
        if self.import_panel.loading || self.import_panel.importing || self.import_panel.switching_profile {
            return;
        }
        self.export_panel.open = false;
        // Open the import modal right away so the user gets immediate in-app feedback even while
        // the native file dialog is opening (or if it fails to open).
        self.import_panel.open = true;
        self.import_panel.mihomo_done = None;
        self.import_panel.error = None;
        cx.notify();
        let is_mihomo = Self::services(cx).capabilities.is_mihomo;
        let prompt_text = if is_mihomo {
            "选择 Surge 导出包 (.zip)、Surge 配置 (.conf) 或 mihomo 配置 (.yaml)"
        } else {
            "选择要导入的 Surge Pilot 配置包 (.zip)"
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt_text.into()),
        });

        cx.spawn(async move |this, cx| {
            let picked = rx.await;
            let path_opt = match picked {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(e)) => {
                    let _ = this.update(cx, |app, cx| {
                        app.import_panel.open = true;
                        app.import_panel.loading = false;
                        app.import_panel.error = Some(format!("打开文件选择器失败: {e}"));
                        cx.notify();
                    });
                    return;
                }
            };

            let Some(zip_path) = path_opt else {
                return;
            };

            let _ = this.update(cx, |app, cx| {
                app.import_panel.open = true;
                app.import_panel.loading = true;
                app.import_panel.importing = false;
                app.import_panel.switching_profile = false;
                app.import_panel.plan = None;
                app.import_panel.mihomo_plan = None;
                app.import_panel.mihomo_done = None;
                app.import_panel.selected.clear();
                app.import_panel.error = None;
                cx.notify();
            });

            let bg = cx.background_executor().clone();
            if is_mihomo {
                let result = bg
                    .spawn(async move { inspect_mihomo_import(&zip_path) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.import_panel.loading = false;
                    match result {
                        Ok(plan) => app.import_panel.mihomo_plan = Some(plan),
                        Err(e) => app.import_panel.error = Some(e),
                    }
                    cx.notify();
                });
                return;
            }

            let result = bg
                .spawn(async move { inspect_import_bundle(&zip_path) })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.import_panel.loading = false;
                match result {
                    Ok(plan) => {
                        app.import_panel.selected = plan
                            .items
                            .iter()
                            .map(|i| i.file_name.clone())
                            .collect();
                        app.import_panel.plan = Some(plan);
                    }
                    Err(e) => {
                        app.import_panel.error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn confirm_import_bundle(&mut self, cx: &mut Context<Self>) {
        if self.import_panel.importing || self.import_panel.loading {
            return;
        }
        if self.import_panel.mihomo_plan.is_some() {
            self.confirm_import_mihomo(cx);
            return;
        }
        let Some(plan) = self.import_panel.plan.as_ref() else {
            return;
        };
        if plan.redacted {
            self.set_status("脱敏导出包包含打码凭据，禁止导入", true, cx);
            return;
        }
        let selected: Vec<String> = plan
            .items
            .iter()
            .filter(|i| self.import_panel.selected.contains(&i.file_name))
            .map(|i| i.file_name.clone())
            .collect();
        if selected.is_empty() {
            self.set_status("请至少选择一个要导入的配置文件", true, cx);
            return;
        }
        let zip_path = plan.zip_path.clone();

        self.import_panel.importing = true;
        self.import_panel.error = None;
        cx.notify();

        let bg = cx.background_executor().clone();
        let backups_port = Self::services(cx).backups;
        let task = bg.spawn(async move {
            let res = import_bundle_to_live(&zip_path, &selected);
            let backups = backups_port.list_backups();
            let ws = if res.is_ok() {
                Some(SurgeWorkspace::load())
            } else {
                None
            };
            (res, backups, ws)
        });

        cx.spawn(async move |this, cx| {
            let (res, backups, new_ws) = task.await;
            let _ = this.update(cx, |app, cx| {
                app.import_panel.importing = false;
                app.backups = backups;
                app.backups_panel.invalidate_caches();
                match res {
                    Ok(summary) => {
                        if let Some(ws) = new_ws {
                            app.saved = ws.clone();
                            app.workspace = ws;
                        }
                        if summary.warnings.is_empty() {
                            app.import_panel.open = false;
                            if !summary.deferred_subscriptions.is_empty() {
                                let count = summary.deferred_subscriptions.len();
                                app.switch_view(ActiveView::Subscriptions, cx);
                                app.set_status(
                                    format!(
                                        "已导入并启用主配置；{count} 个订阅暂不可用已暂缓，可在上方卡片恢复或替换"
                                    ),
                                    false,
                                    cx,
                                );
                            } else {
                                let reload_note = if let Some(ref switched) = summary.switched_profile {
                                    format!(" · 已切换到 {switched}")
                                } else if summary.reloaded_surge {
                                    " · Surge 已重载".to_string()
                                } else {
                                    String::new()
                                };
                                let backup_note = if summary.safety_backup_name.is_empty() {
                                    String::new()
                                } else {
                                    format!(" · 安全备份 {}", summary.safety_backup_name)
                                };
                                app.set_status(
                                    format!(
                                        "已导入 {} 个配置文件{reload_note}{backup_note}",
                                        summary.restored_files.len()
                                    ),
                                    false,
                                    cx,
                                );
                            }
                        } else {
                            // Keep modal open so non-fatal warnings can be read fully
                            // (toast auto-hides in a few seconds).
                            let backup_note = if summary.safety_backup_name.is_empty() {
                                "未生成安全备份".to_string()
                            } else {
                                format!("安全备份 {}", summary.safety_backup_name)
                            };
                            let details = summary
                                .warnings
                                .iter()
                                .map(|w| format!("• {w}"))
                                .collect::<Vec<_>>()
                                .join("\n");
                            app.import_panel.error = Some(format!(
                                "已写入 {} 个配置文件（{backup_note}），但部分生效步骤未完成：\n{details}",
                                summary.restored_files.len()
                            ));
                            app.set_status(
                                format!(
                                    "已导入 {} 个文件，部分生效步骤未完成，请查看提示",
                                    summary.restored_files.len()
                                ),
                                true,
                                cx,
                            );
                        }
                    }
                    Err(e) => {
                        app.import_panel.error = Some(e.clone());
                        app.set_status(format!("导入失败: {e}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_import_mihomo(&mut self, cx: &mut Context<Self>) {
        let Some(plan) = self.import_panel.mihomo_plan.clone() else {
            return;
        };
        let selections_total = plan.policy_group_selections.len();
        self.import_panel.importing = true;
        self.import_panel.error = None;
        self.import_panel.mihomo_done = None;
        cx.notify();

        let bg = cx.background_executor().clone();
        let services = Self::services(cx);
        let task = bg.spawn(async move {
            let res = apply_mihomo_import(&plan);
            let backups = services.backups.list_backups();
            let (ws, ready, resources) = if res.is_ok() {
                let ws = SurgeWorkspace::load();
                let ready = services.routing.is_ready();
                let resources = services
                    .resources
                    .fetch_resources(&ws.active_profile_name, &ws.groups);
                (Some(ws), ready, Some(resources))
            } else {
                (None, false, None)
            };
            (res, backups, ws, ready, resources)
        });

        cx.spawn(async move |this, cx| {
            let (res, backups, new_ws, ready, resources) = task.await;
            let _ = this.update(cx, |app, cx| {
                app.import_panel.importing = false;
                app.backups = backups;
                app.backups_panel.invalidate_caches();
                match res {
                    Ok(summary) => {
                        app.surge_cli_ready = ready;
                        if let Some(ws) = new_ws {
                            app.workspace = ws;
                            app.saved = app.workspace.clone();
                            app.rebuild_render_caches();
                        }
                        if let Some(list) = resources {
                            app.external_resources = list;
                            app.subs.invalidate_preview();
                        }
                        app.dns.reload_from_disk();
                        let precheck_note = if summary.prechecked {
                            "已通过 mihomo -t 内核预检".to_string()
                        } else {
                            "未找到 mihomo 内核二进制，已跳过 -t 预检".to_string()
                        };
                        let backup_note = if summary.safety_backup_name.is_empty() {
                            "首次导入（原目录无旧配置，未生成安全备份）".to_string()
                        } else {
                            format!("已自动创建安全备份 {}", summary.safety_backup_name)
                        };
                        let applied_note = if selections_total > 0 {
                            format!(
                                "已恢复 {}/{} 项策略组选择",
                                summary.applied_selections, selections_total
                            )
                        } else {
                            String::new()
                        };
                        let reload_desc = if summary.core_auto_started {
                            "已自动启动 Surge Pilot 独立 mihomo 内核".to_string()
                        } else if summary.reloaded {
                            "已热重载到运行中的 mihomo 内核".to_string()
                        } else {
                            "配置已写入磁盘，当前没有已连接的 mihomo 内核".to_string()
                        };

                        if summary.warnings.is_empty() {
                            app.import_panel.open = false;
                            app.import_panel.mihomo_plan = None;
                            app.set_status(
                                format!("{reload_desc} · {precheck_note} · {backup_note}"),
                                false,
                                cx,
                            );
                        } else {
                            // Keep modal open and show non-fatal notes in a neutral/success result card
                            // (never in the red error box — nothing failed and modal stays closable).
                            let mut meta = vec![precheck_note, backup_note];
                            if !applied_note.is_empty() {
                                meta.push(applied_note);
                            }
                            app.import_panel.mihomo_done = Some(MihomoDoneBanner {
                                headline: reload_desc,
                                meta_lines: meta,
                                notes: summary.warnings,
                            });
                            app.set_status("mihomo 配置已导入，详情见弹窗", false, cx);
                        }
                    }
                    Err(e) => {
                        app.import_panel.error = Some(e.clone());
                        app.set_status(format!("导入失败: {e}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn switch_mihomo_import_profile(&mut self, profile_key: String, cx: &mut Context<Self>) {
        if self.import_panel.loading
            || self.import_panel.importing
            || self.import_panel.switching_profile
        {
            return;
        }
        let Some(current) = self.import_panel.mihomo_plan.as_ref() else {
            return;
        };
        let cur_stem = std::path::Path::new(&current.profile_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&current.profile_name);
        let want_stem = std::path::Path::new(&profile_key)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&profile_key);
        if cur_stem == want_stem {
            return;
        }
        let source_path = current.source_path.clone();
        self.import_panel.switching_profile = true;
        self.import_panel.error = None;
        cx.notify();

        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { inspect_mihomo_import_profile(&source_path, &profile_key) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.import_panel.switching_profile = false;
                match res {
                    Ok(plan) => app.import_panel.mihomo_plan = Some(plan),
                    Err(e) => app.import_panel.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn start_export_dialog(&mut self, cx: &mut Context<Self>) {
        if self.export_panel.exporting {
            return;
        }
        let opts = self.export_panel.opts.clone();
        if self.export_panel.plan.filtered(&opts).is_empty() {
            self.set_status("当前选项下没有可导出的配置文件", true, cx);
            return;
        }

        let dir = default_export_dir();
        let suggested = default_export_filename(opts.redact_secrets);
        let active_profile = self.workspace.active_profile_name.clone();
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));

        self.export_panel.exporting = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let picked = rx.await;
            let dest_opt = match picked {
                Ok(Ok(opt)) => opt,
                Ok(Err(e)) => {
                    let _ = this.update(cx, |app, cx| {
                        app.export_panel.exporting = false;
                        app.set_status(format!("打开保存对话框失败: {e}"), true, cx);
                    });
                    return;
                }
                Err(_) => None,
            };

            let Some(dest) = dest_opt else {
                let _ = this.update(cx, |app, cx| {
                    app.export_panel.exporting = false;
                    cx.notify();
                });
                return;
            };

            let bg = cx.background_executor().clone();
            let result = bg
                .spawn(async move { export_bundle_to_path(&dest, &active_profile, &opts) })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.export_panel.exporting = false;
                match result {
                    Ok(summary) => {
                        app.export_panel.open = false;
                        let mode = if summary.redacted {
                            "脱敏"
                        } else {
                            "原样"
                        };
                        let name = summary
                            .output_path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("export.zip");
                        app.set_status(
                            format!(
                                "已导出（{mode}）{name} · {} 个文件 ({})",
                                summary.file_count,
                                format_bytes(summary.total_size_bytes)
                            ),
                            false,
                            cx,
                        );
                    }
                    Err(e) => {
                        app.set_status(format!("导出失败: {e}"), true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn render_export_modal(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.export_panel.open {
            return None;
        }

        let is_mihomo = Self::services(cx).capabilities.is_mihomo;
        let panel = &self.export_panel;
        let opts = &panel.opts;
        let selected = panel.plan.filtered(opts);
        let selected_count = selected.len();
        let selected_bytes = panel.plan.selected_bytes(opts);
        let can_export = selected_count > 0 && !panel.exporting;

        let scope_row = |id: &'static str,
                         checked: bool,
                         title: &'static str,
                         desc: &'static str,
                         enabled: bool,
                         cx: &mut Context<Self>,
                         on_toggle: Box<dyn Fn(&mut SurgePilotApp, &mut Context<SurgePilotApp>)>| {
            h_flex()
                .id(id)
                .test_support()
                .w_full()
                .px_3()
                .py_2p5()
                .rounded_lg()
                .border_1()
                .border_color(if checked && enabled {
                    p.accent.opacity(0.45)
                } else {
                    p.border
                })
                .bg(if checked && enabled {
                    p.accent_soft.opacity(0.55)
                } else {
                    p.surface_subtle
                })
                .items_center()
                .justify_between()
                .gap_3()
                .when(enabled, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.border_color(p.accent.opacity(0.65)))
                        .on_click(cx.listener(move |this, _, _, cx| on_toggle(this, cx)))
                })
                .when(!enabled, |el| el.opacity(0.5))
                .child(
                    h_flex()
                        .items_center()
                        .gap_2p5()
                        .min_w_0()
                        .child(
                            div()
                                .w(px(16.))
                                .h(px(16.))
                                .rounded(px(4.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .border_1()
                                .border_color(if checked && enabled {
                                    p.accent
                                } else {
                                    p.border_strong
                                })
                                .bg(if checked && enabled {
                                    p.accent
                                } else {
                                    p.surface
                                })
                                .when(checked && enabled, |el| {
                                    el.child(
                                        Icon::new(IconName::Check)
                                            .size(px(11.))
                                            .text_color(p.accent_fg),
                                    )
                                }),
                        )
                        .child(
                            v_flex()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.fg)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.fg_muted)
                                        .child(desc),
                                ),
                        ),
                )
        };

        let mode_card = |id: &'static str,
                         active: bool,
                         title: &'static str,
                         subtitle: &'static str,
                         icon: IconName,
                         accent_color: Hsla,
                         set_redact: bool,
                         cx: &mut Context<Self>| {
            v_flex()
                .id(id)
                .test_support()
                .flex_1()
                .min_w_0()
                .p_3()
                .gap_1()
                .rounded_lg()
                .border_1()
                .border_color(if active { accent_color } else { p.border })
                .bg(if active {
                    accent_color.opacity(0.09)
                } else {
                    p.surface_subtle
                })
                .cursor_pointer()
                .hover(move |s| s.border_color(accent_color.opacity(0.7)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.export_panel.opts.redact_secrets = set_redact;
                    cx.notify();
                }))
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Icon::new(icon)
                                        .size(px(13.))
                                        .text_color(if active { accent_color } else { p.fg_muted }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if active { p.fg } else { p.fg_secondary })
                                        .child(title),
                                ),
                        )
                        .when(active, |el| {
                            el.child(
                                Icon::new(IconName::CircleCheck)
                                    .size(px(13.))
                                    .text_color(accent_color),
                            )
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .child(subtitle),
                )
        };

        let file_rows: Vec<AnyElement> = if selected.is_empty() {
            vec![
                div()
                    .py_4()
                    .text_center()
                    .text_xs()
                    .text_color(p.fg_muted)
                    .child("未选中任何配置文件")
                    .into_any_element(),
            ]
        } else {
            selected
                .iter()
                .map(|item| {
                    h_flex()
                        .w_full()
                        .px_2p5()
                        .py_1p5()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .border_b_1()
                        .border_color(p.border.opacity(0.6))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    Icon::new(IconName::FileText)
                                        .size(px(12.))
                                        .text_color(if item.category.is_surgepilot() {
                                            p.accent
                                        } else {
                                            p.fg_muted
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.fg)
                                        .truncate()
                                        .child(item.file_name.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(p.surface)
                                        .border_1()
                                        .border_color(p.border)
                                        .text_color(p.fg_muted)
                                        .flex_shrink_0()
                                        .child(if is_mihomo
                                            && item.category
                                                == crate::surge::export::ExportFileCategory::SurgeMainProfile
                                        {
                                            "mihomo 主配置"
                                        } else {
                                            item.category.label()
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .flex_shrink_0()
                                .child(format_bytes(item.size_bytes)),
                        )
                        .into_any_element()
                })
                .collect()
        };

        let modal = card(p)
            .w(px(560.))
            .max_w_full()
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .shadow(vec![BoxShadow {
                color: p.shadow_strong,
                offset: point(px(0.), px(12.)),
                blur_radius: px(32.),
                spread_radius: px(0.),
                inset: false,
            }])
            // Stop backdrop click from firing when clicking inside modal
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // Header
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_start()
                    .gap_3()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(IconName::ExternalLink)
                                            .size(px(15.))
                                            .text_color(p.accent),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .child("导出配置包（.zip）"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .child(if is_mihomo {
                                        "打包 mihomo 主配置与本地 Provider / 规则集，附带 manifest.json 与 RESTORE.md 恢复说明"
                                    } else {
                                        "打包 SurgePilot 独立配置与 Surge 订阅配置，附带 manifest.json 与 RESTORE.md 恢复说明"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("export-modal-close")
                            .test_support()
                            .p_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover))
                            .on_click(cx.listener(|this, _, _, cx| this.close_export_modal(cx)))
                            .child(Icon::new(IconName::Close).size(px(14.)).text_color(p.fg_muted)),
                    ),
            )
            // Scope toggles
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_secondary)
                            .child("导出范围"),
                    )
                    .when(!is_mihomo || panel.plan.has_surgepilot(), |el| {
                        el.child(scope_row(
                            "export-scope-surgepilot",
                            opts.include_surgepilot,
                            "SurgePilot 独立配置",
                            "SurgePilot.dconf、SurgePilot-Host.dconf、SurgePilot.sgmodule",
                            panel.plan.has_surgepilot(),
                            cx,
                            Box::new(|app, cx| {
                                app.export_panel.opts.include_surgepilot =
                                    !app.export_panel.opts.include_surgepilot;
                                cx.notify();
                            }),
                        ))
                    })
                    .child(scope_row(
                        "export-scope-surge",
                        opts.include_surge_profiles,
                        if is_mihomo {
                            "mihomo 主配置与本地 Provider"
                        } else {
                            "Surge 主配置与订阅文件"
                        },
                        if is_mihomo {
                            "config.yaml、本地 providers / ruleset 文件（远程订阅将记录在清单中，支持另一台设备一键导入）"
                        } else {
                            "主配置 .conf、策略引用与本地 .list（检测到远程订阅将记录在清单中）"
                        },
                        panel.plan.has_surge_profiles(),
                        cx,
                        Box::new(|app, cx| {
                            app.export_panel.opts.include_surge_profiles =
                                !app.export_panel.opts.include_surge_profiles;
                            cx.notify();
                        }),
                    )),
            )
            // Privacy mode selector
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_secondary)
                            .child("私有链接与凭据"),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(mode_card(
                                "export-mode-raw",
                                !opts.redact_secrets,
                                "原样导出（迁移恢复）",
                                "保留订阅链接与节点凭据，文件权限设为 0600，可直接用于新电脑恢复",
                                IconName::HardDrive,
                                p.warning,
                                false,
                                cx,
                            ))
                            .child(mode_card(
                                "export-mode-redacted",
                                opts.redact_secrets,
                                "脱敏导出（分享排查）",
                                "隐藏私有链接路径、参数与密码凭据，不可直接用于恢复",
                                IconName::EyeOff,
                                p.accent,
                                true,
                                cx,
                            )),
                    ),
            )
            // Preview list
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_secondary)
                                    .child(format!(
                                        "将导出 {selected_count} 个文件（{}）",
                                        format_bytes(selected_bytes)
                                    )),
                            )
                            .when(
                                opts.include_surge_profiles && panel.plan.subscription_count > 0,
                                |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .child(format!(
                                                "含 {} 个外部订阅/规则源引用",
                                                panel.plan.subscription_count
                                            )),
                                    )
                                },
                            ),
                    )
                    .child(
                        div()
                            .id("export-file-preview")
                            .w_full()
                            .max_h(px(168.))
                            .overflow_y_scrollbar()
                            .rounded_lg()
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface_subtle)
                            .children(file_rows),
                    ),
            )
            // Warning banner for unredacted export
            .when(!opts.redact_secrets, |el| {
                el.child(
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(p.warning.opacity(0.11))
                        .border_1()
                        .border_color(p.warning.opacity(0.32))
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .size(px(13.))
                                .text_color(p.warning)
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.warning)
                                .child("原样导出包含私有订阅链接和节点密码，请仅存放在可信位置，勿公开分享。"),
                        ),
                )
            })
            // Footer actions
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .items_center()
                    .gap_2()
                    .pt_1()
                    .child(
                        div()
                            .id("export-modal-cancel")
                            .test_support()
                            .px_3()
                            .py_1p5()
                            .rounded_lg()
                            .border_1()
                            .border_color(p.border_strong)
                            .bg(p.surface)
                            .text_xs()
                            .text_color(p.fg_secondary)
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover))
                            .on_click(cx.listener(|this, _, _, cx| this.close_export_modal(cx)))
                            .child("取消"),
                    )
                    .child(
                        h_flex()
                            .id("export-modal-confirm")
                            .test_support()
                            .px_3p5()
                            .py_1p5()
                            .rounded_lg()
                            .bg(if can_export {
                                p.primary_bg()
                            } else {
                                p.surface_subtle.into()
                            })
                            .text_color(if can_export {
                                p.accent_fg
                            } else {
                                p.fg_muted
                            })
                            .when(can_export, |el| {
                                el.shadow(p.accent_shadows())
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.primary_bg_hover()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_export_dialog(cx);
                                    }))
                            })
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if panel.exporting {
                                spinning_icon("export-spinner", px(12.), p.fg_muted)
                                    .into_any_element()
                            } else {
                                Icon::new(IconName::FolderOpen)
                                    .size(px(12.))
                                    .text_color(if can_export {
                                        p.accent_fg
                                    } else {
                                        p.fg_muted
                                    })
                                    .into_any_element()
                            })
                            .child(if panel.exporting {
                                "正在导出…"
                            } else {
                                "选择位置并导出…"
                            }),
                    ),
            );

        Some(
            super::components::modal_backdrop("export-modal-backdrop", p)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.close_export_modal(cx)),
                )
                .child(modal)
                .into_any_element(),
        )
    }

    pub(super) fn render_import_modal(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.import_panel.open {
            return None;
        }

        let panel = &self.import_panel;
        let selected_count = panel
            .plan
            .as_ref()
            .map(|pl| {
                pl.items
                    .iter()
                    .filter(|i| panel.selected.contains(&i.file_name))
                    .count()
            })
            .unwrap_or(0);
        let is_redacted = panel.plan.as_ref().is_some_and(|pl| pl.redacted);
        let is_mihomo_view = Self::services(cx).capabilities.is_mihomo
            || panel.mihomo_plan.is_some()
            || (panel.plan.is_none() && panel.error.as_deref().is_some_and(|e| e.contains("mihomo")));
        let can_import = !panel.loading
            && !panel.importing
            && !panel.switching_profile
            && panel.mihomo_done.is_none()
            && if panel.mihomo_plan.is_some() {
                true
            } else {
                !is_redacted && panel.plan.is_some() && selected_count > 0
            };

        let content: AnyElement = if let Some(done) = &panel.mihomo_done {
            let meta_rows: Vec<AnyElement> = done
                .meta_lines
                .iter()
                .map(|m| {
                    div()
                        .text_xs()
                        .text_color(p.fg_secondary)
                        .child(format!("• {m}"))
                        .into_any_element()
                })
                .collect();
            let note_rows: Vec<AnyElement> = done
                .notes
                .iter()
                .map(|w| {
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_1p5()
                        .child(
                            Icon::new(IconName::CircleAlert)
                                .size(px(12.))
                                .text_color(p.warning)
                                .flex_shrink_0()
                                .mt_0p5(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .whitespace_normal()
                                .text_color(p.fg_secondary)
                                .child(w.clone()),
                        )
                        .into_any_element()
                })
                .collect();
            v_flex()
                .gap_3()
                .child(
                    v_flex()
                        .gap_1p5()
                        .px_3()
                        .py_3()
                        .rounded_lg()
                        .bg(p.success.opacity(0.1))
                        .border_1()
                        .border_color(p.success.opacity(0.32))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Icon::new(IconName::Check)
                                        .size(px(14.))
                                        .text_color(p.success),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.fg)
                                        .child(done.headline.clone()),
                                ),
                        )
                        .children(meta_rows),
                )
                .when(!note_rows.is_empty(), |el| {
                    el.child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_secondary)
                                    .child(format!("非致命提醒（不影响已写入配置的使用，{} 条）", note_rows.len())),
                            )
                            .child(
                                div()
                                    .id("import-mihomo-done-notes")
                                    .test_support()
                                    .w_full()
                                    .max_h(px(240.))
                                    .overflow_y_scrollbar()
                                    .p_2p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border)
                                    .bg(p.surface_subtle)
                                    .child(v_flex().gap_1p5().children(note_rows)),
                            ),
                    )
                })
                .into_any_element()
        } else if panel.loading {
            h_flex()
                .w_full()
                .py_8()
                .justify_center()
                .items_center()
                .gap_2()
                .child(spinning_icon("import-load-spinner", px(14.), p.accent))
                .child(
                    div()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .child("正在校验并读取配置包…"),
                )
                .into_any_element()
        } else if let Some(plan) = &panel.plan {
            let file_rows: Vec<AnyElement> = plan
                .items
                .iter()
                .map(|item| {
                    let fname = item.file_name.clone();
                    let checked = panel.selected.contains(&fname);
                    let interactive = !is_redacted && !panel.importing;
                    h_flex()
                        .id(SharedString::from(format!("import-item-{}", item.file_name)))
                        .test_support()
                        .w_full()
                        .px_2p5()
                        .py_1p5()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .border_b_1()
                        .border_color(p.border.opacity(0.6))
                        .when(interactive, |el| {
                            el.cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.import_panel.selected.remove(&fname) {
                                        this.import_panel.selected.insert(fname.clone());
                                    }
                                    cx.notify();
                                }))
                        })
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div()
                                        .w(px(14.))
                                        .h(px(14.))
                                        .rounded(px(3.))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .border_1()
                                        .border_color(if checked && !is_redacted {
                                            p.accent
                                        } else {
                                            p.border_strong
                                        })
                                        .bg(if checked && !is_redacted {
                                            p.accent
                                        } else {
                                            p.surface
                                        })
                                        .when(checked && !is_redacted, |el| {
                                            el.child(
                                                Icon::new(IconName::Check)
                                                    .size(px(10.))
                                                    .text_color(p.accent_fg),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.fg)
                                        .truncate()
                                        .child(item.file_name.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(if item.already_exists {
                                            p.warning.opacity(0.14)
                                        } else {
                                            p.success.opacity(0.14)
                                        })
                                        .text_color(if item.already_exists {
                                            p.warning
                                        } else {
                                            p.success
                                        })
                                        .flex_shrink_0()
                                        .child(if item.already_exists { "覆盖" } else { "新增" }),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .flex_shrink_0()
                                .child(if item.size_bytes > 0 {
                                    format_bytes(item.size_bytes)
                                } else {
                                    item.category.label().to_string()
                                }),
                        )
                        .into_any_element()
                })
                .collect();

            let zip_name = plan
                .zip_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("export.zip")
                .to_string();
            let meta_line = if plan.has_manifest {
                format!(
                    "{zip_name} · v{} · 导出于 {}",
                    if plan.app_version.is_empty() {
                        "?"
                    } else {
                        &plan.app_version
                    },
                    if plan.exported_at_local.is_empty() {
                        "未知时间"
                    } else {
                        &plan.exported_at_local
                    }
                )
            } else {
                format!("{zip_name} · 未包含 manifest.json，按 profiles/ 目录解析")
            };

            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_secondary)
                                .truncate()
                                .child(meta_line),
                        )
                        .child(
                            div()
                                .text_xs()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .flex_shrink_0()
                                .bg(if plan.redacted {
                                    p.danger.opacity(0.14)
                                } else {
                                    p.success.opacity(0.14)
                                })
                                .text_color(if plan.redacted { p.danger } else { p.success })
                                .child(if plan.redacted { "脱敏包" } else { "完整包" }),
                        ),
                )
                .when(is_redacted, |el| {
                    el.child(
                        h_flex()
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded_lg()
                            .bg(p.danger.opacity(0.11))
                            .border_1()
                            .border_color(p.danger.opacity(0.32))
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::CircleAlert)
                                    .size(px(13.))
                                    .text_color(p.danger)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.danger)
                                    .child("此配置包为脱敏导出，私有链接与凭据已打码，禁止导入以免覆盖真实配置。"),
                            ),
                    )
                })
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.fg_secondary)
                                .child(format!(
                                    "选择要恢复的文件（已选 {selected_count} / {}）",
                                    plan.items.len()
                                )),
                        )
                        .child(
                            div()
                                .id("import-file-preview")
                                .w_full()
                                .max_h(px(200.))
                                .overflow_y_scrollbar()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border)
                                .bg(p.surface_subtle)
                                .children(file_rows),
                        ),
                )
                .when(!is_redacted, |el| {
                    let mut hint = if plan.active_profile.trim().is_empty() {
                        "导入前会自动创建 PreRestore_ 安全快照备份当前 Profiles，写入后自动重载 Surge；若重载失败会自动回滚。".to_string()
                    } else {
                        format!(
                            "导入前会自动创建 PreRestore_ 安全快照。写入后自动启用 SurgePilot 模块并切换主配置为「{}」；若订阅链接暂不可用，会先暂缓对应订阅让主配置正常启用，之后可在订阅页恢复或替换。",
                            plan.active_profile.trim()
                        )
                    };
                    if !plan.policy_group_selections.is_empty() {
                        hint.push_str(&format!(
                            " 主配置加载成功后将恢复 {} 个策略组的节点选择与出站模式。",
                            plan.policy_group_selections.len()
                        ));
                    }
                    el.child(div().text_xs().text_color(p.fg_muted).child(hint))
                })
                .into_any_element()
        } else if let Some(mplan) = &panel.mihomo_plan {
            let stat_rows: Vec<AnyElement> = mplan
                .stats_lines
                .iter()
                .map(|line| {
                    div()
                        .text_xs()
                        .text_color(p.fg_secondary)
                        .child(format!("• {line}"))
                        .into_any_element()
                })
                .collect();
            let profile_chips: Vec<AnyElement> = mplan
                .available_profiles
                .iter()
                .enumerate()
                .map(|(idx, fname)| {
                    let stem = std::path::Path::new(fname)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(fname);
                    let active = stem == mplan.profile_name;
                    let key = fname.clone();
                    h_flex()
                        .id(SharedString::from(format!("import-profile-chip-{idx}")))
                        .test_support()
                        .px_2p5()
                        .py_1()
                        .rounded_lg()
                        .border_1()
                        .border_color(if active { p.accent } else { p.border_strong })
                        .bg(if active {
                            p.accent.opacity(0.14)
                        } else {
                            p.surface
                        })
                        .text_xs()
                        .text_color(if active { p.accent } else { p.fg_secondary })
                        .when(!panel.switching_profile, |el| {
                            el.cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.switch_mihomo_import_profile(key.clone(), cx);
                                }))
                        })
                        .child(fname.clone())
                        .into_any_element()
                })
                .collect();
            let warning_rows: Vec<AnyElement> = mplan
                .warnings
                .iter()
                .map(|w| {
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_1p5()
                        .child(
                            Icon::new(IconName::CircleAlert)
                                .size(px(12.))
                                .text_color(p.warning)
                                .flex_shrink_0()
                                .mt_0p5(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .whitespace_normal()
                                .text_color(p.fg_secondary)
                                .child(w.clone()),
                        )
                        .into_any_element()
                })
                .collect();

            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_secondary)
                                .truncate()
                                .child(format!("{} · {}", mplan.source_name, mplan.kind_label)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .flex_shrink_0()
                                .bg(p.success.opacity(0.14))
                                .text_color(p.success)
                                .child("将转为 mihomo YAML"),
                        ),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.fg)
                                .child(format!("目标配置: {}", mplan.profile_name)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .child(mplan.target_path.display().to_string()),
                        )
                        .children(stat_rows),
                )
                .when(mplan.available_profiles.len() > 1, |el| {
                    el.child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg_secondary)
                                            .child("主配置选择（TAG.conf / 小飞象.conf 等机场订阅配置各自独立，可切换预览）"),
                                    )
                                    .when(panel.switching_profile, |e2| {
                                        e2.child(spinning_icon("import-profile-spin", px(12.), p.accent))
                                    }),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .max_h(px(90.))
                                    .overflow_y_scrollbar()
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .flex_wrap()
                                            .gap_1p5()
                                            .children(profile_chips),
                                    ),
                            ),
                    )
                })
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.fg_secondary)
                                .child(if mplan.warnings.is_empty() {
                                    "转换提示（无未迁移项）".to_string()
                                } else {
                                    format!("需注意的未完全迁移项（{}）", mplan.warnings.len())
                                }),
                        )
                        .when(!warning_rows.is_empty(), |el| {
                            el.child(
                                div()
                                    .id("import-mihomo-warnings")
                                    .test_support()
                                    .w_full()
                                    .max_h(px(190.))
                                    .overflow_y_scrollbar()
                                    .p_2p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.warning.opacity(0.35))
                                    .bg(p.warning.opacity(0.08))
                                    .child(v_flex().gap_1p5().children(warning_rows)),
                            )
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .whitespace_normal()
                        .child(
                            "Surge Pilot 独立托管 mihomo（配置写入上方独立目录，不改动 FlClash）。导入前先用 mihomo -t 预检，通过后备份并写入：若内核已在运行则热重载，未运行则自动拉起独立 mihomo 内核；保留有效 external-controller 并尽量恢复策略组选择。",
                        ),
                )
                .into_any_element()
        } else {
            let idle_hint = if is_mihomo_view {
                "点击下方按钮选择要导入的文件，或直接将 .zip / .conf / .yaml 路径交给文件对话框。选择后会先解析预览并执行 mihomo -t 预检，确认无误后再写入。"
            } else {
                "点击下方按钮选择要恢复的 Surge Pilot 导出包（.zip），读取后会先展示包含的文件清单，确认后再备份并恢复。"
            };
            v_flex()
                .w_full()
                .items_center()
                .gap_3()
                .px_4()
                .py_6()
                .rounded_lg()
                .border_1()
                .border_color(p.border)
                .bg(p.surface_subtle)
                .child(
                    Icon::new(IconName::FolderOpen)
                        .size(px(26.))
                        .text_color(p.accent),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.fg)
                        .child("选择要导入的配置文件"),
                )
                .child(
                    div()
                        .max_w(px(440.))
                        .text_xs()
                        .text_color(p.fg_muted)
                        .text_center()
                        .whitespace_normal()
                        .child(idle_hint),
                )
                .child(
                    h_flex()
                        .id("import-pick-file")
                        .test_support()
                        .px_3p5()
                        .py_1p5()
                        .rounded_lg()
                        .bg(p.primary_bg())
                        .text_color(p.accent_fg)
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.primary_bg_hover()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.start_import_picker(cx);
                        }))
                        .child(Icon::new(IconName::FolderOpen).size(px(12.)).text_color(p.accent_fg))
                        .child("选择文件…"),
                )
                .into_any_element()
        };

        let modal = card(p)
            .w(px(540.))
            .max_w_full()
            .max_h(px(760.))
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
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
                    .gap_3()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(IconName::FolderOpen)
                                            .size(px(15.))
                                            .text_color(p.accent),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .child(if is_mihomo_view {
                                                "导入配置到 mihomo"
                                            } else {
                                                "导入配置包（.zip）"
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .child(if is_mihomo_view {
                                        "支持 Surge Pilot 导出包 (.zip，自动转换)、Surge .conf 或 mihomo .yaml"
                                    } else {
                                        "从原样导出包恢复 SurgePilot 独立配置与 Surge 配置文件"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("import-modal-close")
                            .test_support()
                            .p_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover))
                            .on_click(cx.listener(|this, _, _, cx| this.close_import_modal(cx)))
                            .child(Icon::new(IconName::Close).size(px(14.)).text_color(p.fg_muted)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .max_h(px(540.))
                    .overflow_y_scrollbar()
                    .child(content),
            )
            .when_some(panel.error.clone(), |el, err| {
                el.child(
                    div()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(p.danger.opacity(0.11))
                        .border_1()
                        .border_color(p.danger.opacity(0.32))
                        .child(
                            div()
                                .id("import-error-scroll")
                                .test_support()
                                .w_full()
                                .max_h(px(160.))
                                .overflow_y_scrollbar()
                                .child(
                                    div()
                                        .w_full()
                                        .text_xs()
                                        .whitespace_normal()
                                        .text_color(p.danger)
                                        .child(err),
                                ),
                        ),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .pt_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .when(is_mihomo_view, |el| {
                                el.child(
                                    h_flex()
                                        .id("import-open-mihomo-core")
                                        .test_support()
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface)
                                        .text_xs()
                                        .text_color(p.fg_secondary)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(p.surface_hover))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_mihomo_core_modal(window, cx);
                                        }))
                                        .child("mihomo 内核设置"),
                                )
                            })
                            .child(
                                div()
                                    .id("import-modal-cancel")
                                    .test_support()
                                    .px_3()
                                    .py_1p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface)
                                    .text_xs()
                                    .text_color(p.fg_secondary)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover))
                                    .on_click(cx.listener(|this, _, _, cx| this.close_import_modal(cx)))
                                    .child(if panel.mihomo_done.is_some() { "关闭" } else { "取消" }),
                            ),
                    )
                    .when(panel.mihomo_done.is_none(), |el| {
                        el.child(
                            h_flex()
                                .id("import-modal-confirm")
                                .test_support()
                                .px_3p5()
                                .py_1p5()
                                .rounded_lg()
                                .bg(if can_import {
                                    p.primary_bg()
                                } else {
                                    p.surface_subtle.into()
                                })
                                .text_color(if can_import {
                                    p.accent_fg
                                } else {
                                    p.fg_muted
                                })
                                .when(can_import, |el| {
                                    el.shadow(p.accent_shadows())
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(p.primary_bg_hover()))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm_import_bundle(cx);
                                        }))
                                })
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(if panel.importing {
                                    spinning_icon("import-spinner", px(12.), p.fg_muted)
                                        .into_any_element()
                                } else {
                                    Icon::new(IconName::Check)
                                        .size(px(12.))
                                        .text_color(if can_import {
                                            p.accent_fg
                                        } else {
                                            p.fg_muted
                                        })
                                        .into_any_element()
                                })
                                .child(if panel.importing {
                                    "正在预检并导入…"
                                } else {
                                    "备份并导入"
                                }),
                        )
                    }),
            );

        Some(
            super::components::modal_backdrop("import-modal-backdrop", p)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.close_import_modal(cx)),
                )
                .child(modal)
                .into_any_element(),
        )
    }
}
