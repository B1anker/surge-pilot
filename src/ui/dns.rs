use super::style::{Palette, animated_panel, card, color_dot, spinning_icon};
use super::*;
use crate::surge::hosts::{Edit, Hosts, lookup};
use std::collections::BTreeSet;

pub(super) struct Panel {
    data: Result<Hosts, String>,
    query: Entity<InputState>,
    address: Entity<InputState>,
    remote: bool,
    fixed: bool,
    selected: BTreeSet<usize>,
    pub(super) history: Vec<String>,
    confirm: bool,
    result: String,
    checking: bool,
}

impl Panel {
    pub fn new(window: &mut Window, cx: &mut Context<SurgePilotApp>) -> (Self, Subscription) {
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索域名 / 地址，或输入新域名"));
        let address =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入 IP 地址，如 223.5.5.5"));
        let sub = cx.subscribe_in(&query, window, |app, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                app.dns.selected.clear();
                app.dns.confirm = false;
                app.dns.result.clear();
                cx.notify()
            }
            if matches!(ev, InputEvent::PressEnter { .. }) {
                app.dns_check(cx)
            }
        });
        (
            Self {
                data: Hosts::load(),
                query,
                address,
                remote: false,
                fixed: false,
                selected: BTreeSet::new(),
                history: vec![],
                confirm: false,
                result: String::new(),
                checking: false,
            },
            sub,
        )
    }
}

impl SurgePilotApp {
    fn dns_check(&mut self, cx: &mut Context<Self>) {
        let raw = self.dns.query.read(cx).value().trim().to_owned();
        if raw.is_empty() {
            return;
        }
        self.dns.checking = true;
        self.dns.result = "正在向 Surge 查询 DNS 解析…".into();
        cx.notify();
        let q = raw.clone();
        let task = cx.background_executor().spawn(async move { lookup(&q) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                app.dns.checking = false;
                if app.dns.query.read(cx).value().trim() == raw {
                    app.dns.result = result.unwrap_or_else(|e| e);
                    cx.notify()
                }
            });
        })
        .detach();
    }

    pub(super) fn host_undo(&mut self, cx: &mut Context<Self>) {
        if let Some(old) = self.dns.history.last() {
            self.host_commit(old.clone(), true, cx)
        }
    }

    fn host_edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let Ok(data) = &self.dns.data else { return };
        match data.edit(&self.dns.selected, edit) {
            Ok(text) => self.host_commit(text, false, cx),
            Err(e) => self.set_status(e, true, cx),
        }
    }

    fn host_commit(&mut self, text: String, undo: bool, cx: &mut Context<Self>) {
        if self.busy || self.workspace.is_draft_mode || self.workspace.error.is_some() {
            self.set_status("当前不可写，请检查正式模式或等待上次操作完成", true, cx);
            return;
        }
        let Ok(old) = self.dns.data.clone() else {
            return;
        };
        self.busy = true;
        self.dns.confirm = false;
        self.set_status("正在备份与校验 Host…", false, cx);
        let task = cx.background_executor().spawn(async move {
            let res = old.apply(text);
            (old.text, res, list_backups())
        });
        cx.spawn(async move |this, cx| {
            let (before, res, backups) = task.await;
            let _ = this.update(cx, move |app, cx| {
                app.busy = false;
                app.backups = backups;
                match res {
                    Ok(v) => {
                        if undo {
                            app.dns.history.pop();
                        } else {
                            app.dns.history.push(before);
                            if app.dns.history.len() > 30 {
                                app.dns.history.remove(0);
                            }
                        }
                        app.dns.data = Ok(v);
                        app.dns.selected.clear();
                        app.dns.result.clear();
                        app.set_status(
                            if undo {
                                "Host 已撤销并读回"
                            } else {
                                "Host 已应用 · 备份与校验完成"
                            },
                            false,
                            cx,
                        );
                    }
                    Err(e) => app.set_status(e, true, cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn render_dns(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let pill_btn = move |id: String, label: String, on: bool| {
            div()
                .id(SharedString::from(id))
                .cursor_pointer()
                .text_xs()
                .font_weight(if on {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .px_3()
                .py_1p5()
                .rounded_lg()
                .border_1()
                .border_color(if on { p.accent } else { p.border_strong })
                .bg(if on { p.accent_soft } else { p.surface })
                .text_color(if on { p.accent } else { p.fg })
                .hover(move |s| {
                    s.bg(if on {
                        p.accent.opacity(0.18)
                    } else {
                        p.surface_hover
                    })
                    .border_color(p.accent)
                })
                .active(move |s| s.bg(p.surface_active))
                .child(label)
        };

        let d = &self.dns;
        let items = d
            .data
            .as_ref()
            .map(|v| v.entries.as_slice())
            .unwrap_or_default();
        let local = items.iter().filter(|r| !r.remote).count();
        let q = d.query.read(cx).value().trim().to_lowercase();
        let filtered: Vec<_> = items
            .iter()
            .filter(|r| {
                r.remote == d.remote
                    && (r.name.to_lowercase().contains(&q)
                        || r.name
                            .strip_prefix("*.")
                            .is_some_and(|suffix| q.ends_with(&format!(".{suffix}")))
                        || r.target.to_lowercase().contains(&q))
            })
            .collect();
        let ids: BTreeSet<_> = filtered
            .iter()
            .filter(|e| !e.remote && !e.protected())
            .map(|e| e.index)
            .collect();
        let n = d.selected.len();

        let rows: Vec<AnyElement> = if filtered.is_empty() {
            vec![
                v_flex()
                    .w_full()
                    .py_10()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(40.))
                            .h(px(40.))
                            .rounded_full()
                            .bg(p.surface_subtle)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::HardDrive)
                                    .size(px(18.))
                                    .text_color(p.fg_muted),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg)
                            .child("没有匹配的 Host 记录"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child("尝试清空搜索词，或在上方直接新增一条本地 Host"),
                    )
                    .into_any_element(),
            ]
        } else {
            filtered
                .iter()
                .map(|r| {
                    let id = r.index;
                    let sel = d.selected.contains(&id);
                    let fixed = !r.target.starts_with("server:");
                    let addr = r.target.trim_start_matches("server:").to_string();
                    let locked = r.protected() || r.remote;
                    let (tag_label, tag_color) = if !r.enabled {
                        ("已停用", p.fg_muted)
                    } else if r.remote {
                        ("远程映射", p.info)
                    } else if r.protected() {
                        ("MagicDNS", p.violet)
                    } else if fixed {
                        ("固定 IP", p.success)
                    } else {
                        ("指定 DNS", p.accent)
                    };

                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .gap_3()
                        .items_center()
                        .px_4()
                        .py_2p5()
                        .border_t_1()
                        .border_color(p.border)
                        .when(sel, |e| e.bg(p.accent_soft.opacity(0.6)))
                        .hover(move |s| s.bg(if sel { p.accent_soft } else { p.surface_hover }))
                        .when(!locked, |e| {
                            e.child(
                                div()
                                    .id(SharedString::from(format!("pick-{id}")))
                                    .w(px(22.))
                                    .h(px(22.))
                                    .rounded_md()
                                    .border_1()
                                    .border_color(if sel { p.accent } else { p.border_strong })
                                    .bg(if sel { p.accent } else { p.surface })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.border_color(p.accent))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        if !app.dns.selected.insert(id) {
                                            app.dns.selected.remove(&id);
                                        }
                                        app.dns.confirm = false;
                                        cx.notify();
                                    }))
                                    .when(sel, |el| {
                                        el.child(
                                            Icon::new(IconName::Check)
                                                .size(px(12.))
                                                .text_color(p.accent_fg),
                                        )
                                    }),
                            )
                        })
                        .when(locked, |e| {
                            e.child(
                                div()
                                    .w(px(22.))
                                    .flex()
                                    .justify_center()
                                    .child(color_dot(tag_color, px(6.))),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .text_color(if r.enabled { p.fg } else { p.fg_muted })
                                .child(r.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(tag_color.opacity(0.12))
                                .text_color(tag_color)
                                .font_weight(FontWeight::MEDIUM)
                                .flex_shrink_0()
                                .child(tag_label),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_color(p.fg_secondary)
                                .truncate()
                                .child(addr.clone()),
                        )
                        .when(locked, |e| {
                            e.child(
                                div()
                                    .text_xs()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(p.surface_subtle)
                                    .text_color(p.fg_muted)
                                    .child(if r.remote { "只读" } else { "已保护" }),
                            )
                        })
                        .when(!locked, |e| {
                            e.child(
                                pill_btn(format!("edit-{id}"), "编辑".into(), false).on_click(
                                    cx.listener(move |app, _, window, cx| {
                                        app.dns.fixed = fixed;
                                        app.dns.selected = BTreeSet::from([id]);
                                        app.dns.confirm = false;
                                        app.dns.address.update(cx, |v, cx| {
                                            v.set_value(addr.clone(), window, cx)
                                        });
                                        cx.notify();
                                    }),
                                ),
                            )
                        })
                        .into_any_element()
                })
                .collect()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_6()
                    .gap_4()
                    .child(
                        card(p)
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2p5()
                                    .child(
                                        h_flex()
                                            .p_1()
                                            .gap_1()
                                            .rounded_lg()
                                            .bg(p.surface_subtle)
                                            .border_1()
                                            .border_color(p.border)
                                            .children([false, true].map(|remote| {
                                                let active = remote == d.remote;
                                                div()
                                                    .id(SharedString::from(format!("scope-{remote}")))
                                                    .px_3()
                                                    .py_1()
                                                    .rounded_md()
                                                    .text_xs()
                                                    .cursor_pointer()
                                                    .when(active, |el| {
                                                        el.bg(p.surface)
                                                            .text_color(p.fg)
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .shadow(p.subtle_shadows())
                                                    })
                                                    .when(!active, |el| {
                                                        el.text_color(p.fg_muted)
                                                            .hover(move |s| s.text_color(p.fg))
                                                    })
                                                    .on_click(cx.listener(move |app, _, window, cx| {
                                                        app.dns.remote = remote;
                                                        app.dns.confirm = false;
                                                        app.dns.selected.clear();
                                                        app.dns
                                                            .query
                                                            .update(cx, |v, cx| v.set_value("", window, cx));
                                                        cx.notify()
                                                    }))
                                                    .child(if remote {
                                                        format!("远程 {}", items.len() - local)
                                                    } else {
                                                        format!("本地 {local}")
                                                    })
                                            })),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .h(px(36.))
                                            .items_center()
                                            .gap_1()
                                            .pl_3()
                                            .pr_2()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .bg(p.surface_subtle)
                                            .child(
                                                Icon::new(IconName::Search)
                                                    .size(px(14.))
                                                    .text_color(p.fg_muted),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .child(Input::new(&d.query).appearance(false)),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .id("lookup")
                                            .px_3()
                                            .py_1p5()
                                            .rounded_lg()
                                            .bg(p.primary_gradient())
                                            .text_color(p.accent_fg)
                                            .items_center()
                                            .gap_1p5()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .shadow(p.accent_shadows())
                                            .hover(move |s| s.bg(p.primary_gradient_hover()))
                                            .on_click(cx.listener(|app, _, _, cx| app.dns_check(cx)))
                                            .when(d.checking, |el| {
                                                el.child(spinning_icon(
                                                    "dns-spin",
                                                    px(12.),
                                                    p.accent_fg,
                                                ))
                                            })
                                            .child("解析 ↵"),
                                    )
                                    .child(
                                        pill_btn("reload-host".into(), "重新读取".into(), false)
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                if app.busy {
                                                    return;
                                                }
                                                let next = Hosts::load();
                                                if next.as_ref().ok().map(|v| &v.text)
                                                    != app.dns.data.as_ref().ok().map(|v| &v.text)
                                                {
                                                    app.dns.history.clear()
                                                }
                                                app.dns.data = next;
                                                app.dns.selected.clear();
                                                app.dns.confirm = false;
                                                if let Err(e) = &app.dns.data {
                                                    app.set_status(e.clone(), true, cx)
                                                } else {
                                                    app.set_status("已重新读取 Surge 当前记录", false, cx)
                                                }
                                            })),
                                    ),
                            )
                            .when(!d.result.is_empty(), |el| {
                                el.child(animated_panel(
                                    "dns-result-panel",
                                    h_flex()
                                        .w_full()
                                        .px_3()
                                        .py_2()
                                        .rounded_lg()
                                        .bg(p.accent_soft)
                                        .border_1()
                                        .border_color(p.accent.opacity(0.22))
                                        .items_center()
                                        .gap_2()
                                        .when(d.checking, |el| {
                                            el.child(spinning_icon(
                                                "dns-res-spin",
                                                px(13.),
                                                p.accent,
                                            ))
                                        })
                                        .when(!d.checking, |el| {
                                            el.child(
                                                Icon::new(IconName::Info)
                                                    .size(px(13.))
                                                    .text_color(p.accent),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.accent)
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(d.result.clone()),
                                        ),
                                ))
                            })
                            .when_some(d.data.as_ref().err(), |el, e| {
                                el.child(
                                    div()
                                        .px_3()
                                        .py_2()
                                        .rounded_lg()
                                        .bg(p.danger.opacity(0.12))
                                        .text_xs()
                                        .text_color(p.danger)
                                        .child(e.clone()),
                                )
                            })
                            .when(!d.remote && d.data.is_ok(), |el| {
                                el.child(
                                    v_flex()
                                        .gap_2p5()
                                        .p_3p5()
                                        .rounded_lg()
                                        .bg(p.surface_subtle)
                                        .border_1()
                                        .border_color(p.border)
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .items_center()
                                                .children([false, true].map(|fixed| {
                                                    pill_btn(
                                                        format!("kind-{fixed}"),
                                                        if fixed {
                                                            "固定 IP".into()
                                                        } else {
                                                            "指定 DNS".into()
                                                        },
                                                        fixed == d.fixed,
                                                    )
                                                    .on_click(cx.listener(
                                                        move |app, _, _, cx| {
                                                            app.dns.fixed = fixed;
                                                            cx.notify()
                                                        },
                                                    ))
                                                }))
                                                .child(
                                                    h_flex()
                                                        .flex_1()
                                                        .h(px(34.))
                                                        .items_center()
                                                        .px_2()
                                                        .rounded_lg()
                                                        .border_1()
                                                        .border_color(p.border_strong)
                                                        .bg(p.surface)
                                                        .child(
                                                            div().flex_1().child(
                                                                Input::new(&d.address)
                                                                    .appearance(false),
                                                            ),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id("host-save")
                                                        .px_3p5()
                                                        .py_1p5()
                                                        .rounded_lg()
                                                        .bg(p.primary_gradient())
                                                        .text_color(p.accent_fg)
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .cursor_pointer()
                                                        .hover(move |s| {
                                                            s.bg(p.primary_gradient_hover())
                                                        })
                                                        .on_click(cx.listener(|app, _, _, cx| {
                                                            let name = app
                                                                .dns
                                                                .query
                                                                .read(cx)
                                                                .value()
                                                                .trim()
                                                                .to_owned();
                                                            let ip = app
                                                                .dns
                                                                .address
                                                                .read(cx)
                                                                .value()
                                                                .trim()
                                                                .to_owned();
                                                            if ip.parse::<std::net::IpAddr>().is_err()
                                                            {
                                                                app.set_status(
                                                                    "请先填写有效的 IP 地址",
                                                                    true,
                                                                    cx,
                                                                );
                                                                return;
                                                            }
                                                            app.host_edit(
                                                                Edit::Set(
                                                                    name,
                                                                    if app.dns.fixed {
                                                                        ip
                                                                    } else {
                                                                        format!("server:{ip}")
                                                                    },
                                                                ),
                                                                cx,
                                                            )
                                                        }))
                                                        .child(if n == 0 {
                                                            "＋ 添加域名".to_string()
                                                        } else {
                                                            format!("应用到 {n} 条")
                                                        }),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .items_center()
                                                .child(
                                                    pill_btn(
                                                        "pick-all".into(),
                                                        if n == 0 {
                                                            "全选筛选结果".into()
                                                        } else {
                                                            "清除选择".into()
                                                        },
                                                        false,
                                                    )
                                                    .on_click(cx.listener(move |app, _, _, cx| {
                                                        if app.dns.selected.is_empty() {
                                                            app.dns.selected = ids.clone()
                                                        } else {
                                                            app.dns.selected.clear()
                                                        }
                                                        app.dns.confirm = false;
                                                        cx.notify()
                                                    })),
                                                )
                                                .when(n == 0, |e| {
                                                    e.child(div().text_xs().text_color(p.fg_muted).child(
                                                        "上方填写域名，或勾选多条记录批量修改 · 支持 *.example.com",
                                                    ))
                                                })
                                                .when(n > 0, |e| {
                                                    e.children([true, false].map(|on| {
                                                        pill_btn(
                                                            format!("enable-{on}"),
                                                            if on { "启用".into() } else { "停用".into() },
                                                            false,
                                                        )
                                                        .on_click(cx.listener(
                                                            move |app, _, _, cx| {
                                                                app.host_edit(Edit::Enable(on), cx)
                                                            },
                                                        ))
                                                    }))
                                                    .child(
                                                        div()
                                                            .id("delete-host")
                                                            .px_3()
                                                            .py_1p5()
                                                            .rounded_lg()
                                                            .border_1()
                                                            .border_color(p.danger.opacity(0.45))
                                                            .bg(p.danger.opacity(0.10))
                                                            .text_xs()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(p.danger)
                                                            .cursor_pointer()
                                                            .hover(move |s| {
                                                                s.bg(p.danger.opacity(0.18))
                                                            })
                                                            .on_click(cx.listener(
                                                                |app, _, _, cx| {
                                                                    if app.dns.confirm {
                                                                        app.host_edit(
                                                                            Edit::Remove,
                                                                            cx,
                                                                        )
                                                                    } else {
                                                                        app.dns.confirm = true;
                                                                        cx.notify()
                                                                    }
                                                                },
                                                            ))
                                                            .child(if d.confirm {
                                                                format!("确认删除 {n} 条")
                                                            } else {
                                                                "删除".into()
                                                            }),
                                                    )
                                                }),
                                        ),
                                )
                            }),
                    )
                    .child(
                        card(p)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                h_flex()
                                    .w_full()
                                    .px_4()
                                    .py_3()
                                    .bg(p.surface_subtle)
                                    .justify_between()
                                    .items_center()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child(if d.remote {
                                                        "远程 Host 映射"
                                                    } else {
                                                        "本地 Host 记录"
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(p.surface)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .text_color(p.fg_muted)
                                                    .child(format!("{} 条", filtered.len())),
                                            ),
                                    ),
                            )
                            .children(rows),
                    ),
            )
    }
}
