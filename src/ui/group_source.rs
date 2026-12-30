use super::style::{Palette, card, spinning_icon};
use super::*;
use crate::surge::group_source::GroupSourceTarget;
use crate::surge::load_group_source_options;

impl SurgePilotApp {
    pub(super) fn open_group_source_modal(&mut self, group_id: String, cx: &mut Context<Self>) {
        self.group_source_modal = Some(group_id);
        cx.notify();
    }

    pub(super) fn close_group_source_modal(&mut self, cx: &mut Context<Self>) {
        if self.group_source_applying {
            return;
        }
        self.group_source_modal = None;
        cx.notify();
    }

    fn apply_group_source_selection(
        &mut self,
        group_id: String,
        target: GroupSourceTarget,
        cx: &mut Context<Self>,
    ) {
        if self.group_source_applying || self.busy {
            self.set_status("正在应用上一项配置变更，请稍候", true, cx);
            return;
        }
        if self.workspace.is_draft_mode || self.workspace.error.is_some() {
            self.set_status("草稿或只读模式下不能切换订阅源", true, cx);
            return;
        }
        if self.dns.has_draft() {
            self.set_status("请先保存或放弃 Host 草稿再切换订阅源", true, cx);
            return;
        }

        let mut candidate = self.workspace.clone();
        let group_for_task = group_id.clone();
        self.group_source_applying = true;
        self.busy = true;
        self.status_message = format!("正在备份并切换「{group_id}」的订阅源…").into();
        self.status_is_error = false;
        cx.notify();

        let services = Self::services(cx);
        let task = cx.background_executor().spawn(async move {
            let result = candidate.set_policy_group_source(&group_for_task, &target);
            let resources = if result.is_ok() {
                candidate.groups = services.routing.list_policy_groups();
                Some(services.resources.fetch_resources(
                    &candidate.active_profile_name,
                    &candidate.groups,
                ))
            } else {
                None
            };
            (candidate, result, resources, services.backups.list_backups())
        });

        cx.spawn(async move |this, cx| {
            let (candidate, result, resources, backups) = task.await;
            let _ = this.update(cx, move |app, cx| {
                app.group_source_applying = false;
                app.busy = false;
                app.backups = backups;
                app.backups_panel.invalidate_caches();
                match result {
                    Ok(()) => {
                        app.workspace.sync_subscription_baseline(&candidate);
                        app.saved.sync_subscription_baseline(&candidate);
                        app.saved.groups = candidate.groups.clone();
                        if !app.dns.has_draft() {
                            app.dns.reload_from_disk();
                        }
                        app.subs.invalidate_preview();
                        if let Some(list) = resources {
                            app.external_resources = list;
                        }
                        app.group_source_modal = None;
                        app.expanded_group_nodes = Some(group_id.clone());
                        app.group_expand_seq = app.group_expand_seq.wrapping_add(1);
                        app.set_status(
                            format!("已切换「{group_id}」的订阅源并重载 Surge"),
                            false,
                            cx,
                        );
                    }
                    Err(reason) => {
                        if candidate.error.is_some() {
                            app.saved.error = candidate.error.clone();
                            app.workspace.error = candidate.error;
                        }
                        app.set_status(reason, true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn render_group_source_modal(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let group_id = self.group_source_modal.as_deref()?;
        let group = self
            .workspace
            .groups
            .iter()
            .find(|g| g.id == group_id)?;
        let options = load_group_source_options(
            &self.workspace.active_profile_name,
            group_id,
            &self.external_resources,
            self.subs.privacy_mode,
        );

        let read_only_hint: Option<&str> = if self.workspace.is_draft_mode
            || self.workspace.error.is_some()
        {
            Some("当前处于草稿或只读模式，暂不能直接修改线上配置。")
        } else if self.dns.has_draft() {
            Some("存在未保存的 Host 草稿，请先保存或放弃后再切换订阅源。")
        } else {
            None
        };

        let option_rows: Vec<AnyElement> = options
            .into_iter()
            .enumerate()
            .map(|(idx, opt)| {
                let target = opt.target.clone();
                let gid = group_id.to_string();
                let is_current = opt.is_current;
                let clickable = !is_current && !self.group_source_applying && read_only_hint.is_none();
                let icon = match &opt.target {
                    GroupSourceTarget::AllProxies => IconName::Network,
                    GroupSourceTarget::PolicyPath(src) if src.contains("://") => IconName::Globe,
                    GroupSourceTarget::PolicyPath(_) => IconName::FileText,
                };
                let border_col = if is_current {
                    p.success.opacity(0.45)
                } else {
                    p.border
                };
                let bg_col = if is_current {
                    p.success.opacity(0.06)
                } else {
                    p.surface
                };

                div()
                    .id(SharedString::from(format!("grp-source-opt-{idx}")))
                    .test_support()
                    .w_full()
                    .px_3()
                    .py_2p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(border_col)
                    .bg(bg_col)
                    .when(clickable, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                    })
                    .when(clickable, |el| {
                        el.on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_group_source_selection(gid.clone(), target.clone(), cx);
                        }))
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .w(px(30.))
                                    .h(px(30.))
                                    .rounded_lg()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .bg(if is_current {
                                        p.success.opacity(0.14)
                                    } else {
                                        p.accent_soft
                                    })
                                    .child(
                                        Icon::new(icon)
                                            .size(px(14.))
                                            .text_color(if is_current { p.success } else { p.accent }),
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
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .truncate()
                                                    .child(opt.label.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .flex_shrink_0()
                                                    .bg(p.surface_subtle)
                                                    .text_size(px(10.))
                                                    .text_color(p.fg_muted)
                                                    .child(opt.badge.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .truncate()
                                            .child(opt.detail.clone()),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .when_some(opt.item_count, |el, n| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .text_color(p.fg_secondary)
                                                .child(format!("{n} 节点")),
                                        )
                                    })
                                    .when(is_current, |el| {
                                        el.child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(p.success.opacity(0.14))
                                                .text_size(px(11.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.success)
                                                .child("当前"),
                                        )
                                    }),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        let modal = card(p)
            .w(px(600.))
            .max_w_full()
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
                    .gap_3()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(IconName::Globe)
                                            .size(px(15.))
                                            .text_color(p.accent),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .child("切换策略组订阅源"),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(p.accent_soft)
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.accent)
                                            .child(group.label.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .child("为该策略组单独指定订阅或节点列表（policy-path），或恢复为聚合全部节点。"),
                            ),
                    )
                    .child(
                        div()
                            .id("group-source-modal-close")
                            .test_support()
                            .p_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover))
                            .on_click(cx.listener(|this, _, _, cx| this.close_group_source_modal(cx)))
                            .child(Icon::new(IconName::Close).size(px(14.)).text_color(p.fg_muted)),
                    ),
            )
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
                    .text_xs()
                    .text_color(p.fg_secondary)
                    .child(
                        div()
                            .truncate()
                            .child(format!("当前节点: {}", group.selected_node)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(p.fg_muted)
                            .child(format!("{} 个可选节点", group.options.len())),
                    ),
            )
            .when_some(read_only_hint, |el, hint| {
                el.child(
                    div()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(p.warning.opacity(0.12))
                        .text_xs()
                        .text_color(p.warning)
                        .child(hint),
                )
            })
            .child(
                div()
                    .w_full()
                    .max_h(px(380.))
                    .overflow_y_scrollbar()
                    .child(v_flex().w_full().gap_2().children(option_rows)),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .pt_1()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.fg_muted)
                            .child("确认前自动备份，写入后经 Surge 校验并重载，失败自动回滚"),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .when(self.group_source_applying, |el| {
                                el.child(spinning_icon(
                                    SharedString::from("group-source-spin"),
                                    px(12.),
                                    p.accent,
                                ))
                            })
                            .child(
                                div()
                                    .id("group-source-cancel")
                                    .test_support()
                                    .px_3()
                                    .py_1p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface)
                                    .text_xs()
                                    .text_color(p.fg)
                                    .when(!self.group_source_applying, |el| {
                                        el.cursor_pointer()
                                            .hover(move |s| s.bg(p.surface_hover))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_group_source_modal(cx);
                                    }))
                                    .child(if self.group_source_applying {
                                        "应用中…"
                                    } else {
                                        "取消"
                                    }),
                            ),
                    ),
            );

        Some(
            div()
                .id("group-source-modal-backdrop")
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
                    cx.listener(|this, _, _, cx| this.close_group_source_modal(cx)),
                )
                .child(modal)
                .into_any_element(),
        )
    }
}
