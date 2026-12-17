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
}
impl Panel {
    pub fn new(window: &mut Window, cx: &mut Context<SurgePilotApp>) -> (Self, Subscription) {
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索域名 / 地址，或输入新域名"));
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("输入 IP 地址"));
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
            },
            sub,
        )
    }
}
impl SurgePilotApp {
    fn dns_check(&mut self, cx: &mut Context<Self>) {
        let raw = self.dns.query.read(cx).value().trim().to_owned();
        self.dns.result = "正在解析…".into();
        cx.notify();
        let q = raw.clone();
        let task = cx.background_executor().spawn(async move { lookup(&q) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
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
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let border = cx.theme().border;
        let soft = cx.theme().secondary;
        let blue = cx.theme().primary;
        let danger = cx.theme().danger;
        let btn = move |id: String, label: String, on: bool| {
            div()
                .id(SharedString::from(id))
                .cursor_pointer()
                .text_xs()
                .px_2p5()
                .py_1p5()
                .rounded_md()
                .bg(if on {
                    blue.opacity(0.13)
                } else {
                    soft.opacity(0.55)
                })
                .text_color(if on { blue } else { fg })
                .hover(move |s| s.bg(blue.opacity(0.20)))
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
        let rows = filtered
            .iter()
            .map(|r| {
                let id = r.index;
                let sel = d.selected.contains(&id);
                let fixed = !r.target.starts_with("server:");
                let addr = r.target.trim_start_matches("server:").to_string();
                let locked = r.protected() || r.remote;
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(border.opacity(0.5))
                    .when(sel, |e| e.bg(blue.opacity(0.06)))
                    .when(!locked, |e| {
                        e.child(
                            btn(
                                format!("pick-{id}"),
                                if sel { "✓".into() } else { "＋".into() },
                                sel,
                            )
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    if !app.dns.selected.insert(id) {
                                        app.dns.selected.remove(&id);
                                    }
                                    app.dns.confirm = false;
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .truncate()
                            .text_color(if r.enabled { fg } else { muted })
                            .child(r.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .w(px(78.))
                            .text_color(if sel { blue } else { muted })
                            .child(if !r.enabled {
                                "已停用"
                            } else if r.remote {
                                "远程映射"
                            } else if r.protected() {
                                "MagicDNS"
                            } else if fixed {
                                "固定 IP"
                            } else {
                                "指定 DNS"
                            }),
                    )
                    .child(div().flex_1().text_sm().truncate().child(addr.clone()))
                    .when(locked, |e| {
                        e.child(div().text_xs().text_color(muted).child(if r.remote {
                            "只读"
                        } else {
                            "已保护"
                        }))
                    })
                    .when(!locked, |e| {
                        e.child(btn(format!("edit-{id}"), "编辑".into(), false).on_click(
                            cx.listener(move |app, _, window, cx| {
                                app.dns.fixed = fixed;
                                app.dns.selected = BTreeSet::from([id]);
                                app.dns.confirm = false;
                                app.dns
                                    .address
                                    .update(cx, |v, cx| v.set_value(addr.clone(), window, cx));
                                cx.notify();
                            }),
                        ))
                    })
            })
            .collect::<Vec<_>>();
        v_flex()
            .size_full()
            .p_5()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .children([false, true].map(|remote| {
                        btn(
                            format!("scope-{remote}"),
                            if remote {
                                format!("远程  {}", items.len() - local)
                            } else {
                                format!("本地  {local}")
                            },
                            remote == d.remote,
                        )
                        .on_click(cx.listener(
                            move |app, _, window, cx| {
                                app.dns.remote = remote;
                                app.dns.confirm = false;
                                app.dns.selected.clear();
                                app.dns
                                    .query
                                    .update(cx, |v, cx| v.set_value("", window, cx));
                                cx.notify()
                            },
                        ))
                    }))
                    .child(div().flex_1().child(Input::new(&d.query)))
                    .child(
                        btn("lookup".into(), "解析 ↵".into(), false)
                            .on_click(cx.listener(|app, _, _, cx| app.dns_check(cx))),
                    )
                    .child(
                        btn("reload-host".into(), "重新读取".into(), false).on_click(cx.listener(
                            |app, _, _, cx| {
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
                            },
                        )),
                    ),
            )
            .when(!d.result.is_empty(), |el| {
                el.child(div().text_xs().text_color(blue).child(d.result.clone()))
            })
            .when_some(d.data.as_ref().err(), |el, e| {
                el.child(div().text_color(danger).child(e.clone()))
            })
            .when(!d.remote && d.data.is_ok(), |el| {
                el.child(
                    v_flex()
                        .gap_2()
                        .p_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(border)
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .children([false, true].map(|fixed| {
                                    btn(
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
                                .child(div().flex_1().child(Input::new(&d.address)))
                                .child(
                                    btn(
                                        "host-save".into(),
                                        if n == 0 {
                                            "添加域名".into()
                                        } else {
                                            format!("应用到 {n} 条")
                                        },
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        |app, _, _, cx| {
                                            let name =
                                                app.dns.query.read(cx).value().trim().to_owned();
                                            let ip =
                                                app.dns.address.read(cx).value().trim().to_owned();
                                            if ip.parse::<std::net::IpAddr>().is_err() {
                                                app.set_status("请先填写有效的 IP 地址", true, cx);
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
                                        },
                                    )),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    btn(
                                        "pick-all".into(),
                                        if n == 0 {
                                            "全选筛选结果".into()
                                        } else {
                                            "清除选择".into()
                                        },
                                        false,
                                    )
                                    .on_click(cx.listener(
                                        move |app, _, _, cx| {
                                            if app.dns.selected.is_empty() {
                                                app.dns.selected = ids.clone()
                                            } else {
                                                app.dns.selected.clear()
                                            }
                                            app.dns.confirm = false;
                                            cx.notify()
                                        },
                                    )),
                                )
                                .when(n == 0, |e| {
                                    e.child(div().text_xs().text_color(muted).child(
                                        "上方填写域名，或点击 ＋ 批量选择 · 支持 *.example.com",
                                    ))
                                })
                                .when(n > 0, |e| {
                                    e.children([true, false].map(|on| {
                                        btn(
                                            format!("enable-{on}"),
                                            if on { "启用".into() } else { "停用".into() },
                                            false,
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, _, cx| {
                                                app.host_edit(Edit::Enable(on), cx)
                                            }),
                                        )
                                    }))
                                    .child(
                                        btn(
                                            "delete-host".into(),
                                            if d.confirm {
                                                format!("确认删除 {n} 条")
                                            } else {
                                                "删除".into()
                                            },
                                            false,
                                        )
                                        .text_color(danger)
                                        .on_click(
                                            cx.listener(|app, _, _, cx| {
                                                if app.dns.confirm {
                                                    app.host_edit(Edit::Remove, cx)
                                                } else {
                                                    app.dns.confirm = true;
                                                    cx.notify()
                                                }
                                            }),
                                        ),
                                    )
                                }),
                        ),
                )
            })
            .child(
                v_flex()
                    .id("host-records")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .children(rows)
                    .when(filtered.is_empty(), |e| {
                        e.child(div().p_4().text_color(muted).child("没有匹配记录"))
                    }),
            )
    }
}
