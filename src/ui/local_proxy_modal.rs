//! Generic modal Entity for creating and editing local static `[Proxy]` entries,
//! with optional parameter cloning from existing subscription proxies and
//! hostname-to-IPv4 pinning.

use super::components::{modal_backdrop, modal_card, notice_banner, status_pill};
use super::style::{Palette, spinning_icon};
use crate::surge::proxies::{
    COMMON_PROTOCOLS, LocalProxyEdit, LocalProxyNode, LocalProxySourceMatch,
    SubscriptionProxyItem, fetch_subscription_proxies, match_local_proxy_source,
    resolve_server_to_ipv4,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

#[derive(Clone, Debug)]
pub(super) enum LocalProxyEvent {
    Save {
        old_name: Option<String>,
        edit: LocalProxyEdit,
    },
    Delete {
        name: String,
    },
    Closed,
}

pub(super) struct LocalProxyModal {
    open: bool,
    editing_old_name: Option<String>,
    editing_node_snapshot: Option<LocalProxyNode>,
    matched_source: Option<LocalProxySourceMatch>,
    original_masked_params: String,
    protocol: String,
    name_input: Entity<InputState>,
    server_input: Entity<InputState>,
    port_input: Entity<InputState>,
    params_input: Entity<InputState>,
    edit_params_explicitly: bool,
    cloned_params_override: Option<String>,
    // Optional clone-from-subscription helper
    clone_open: bool,
    clone_pin_ip: bool,
    clone_loading: bool,
    resolving_ip: bool,
    clone_search: Entity<InputState>,
    subscription_nodes: Vec<SubscriptionProxyItem>,
    confirm_delete: bool,
    busy: bool,
    error: Option<String>,
    note: Option<String>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<LocalProxyEvent> for LocalProxyModal {}

impl LocalProxyModal {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("例如 HomeStatic、Backup US")
        });
        let server_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("服务器 IP 或域名，例如 183.134.24.58")
        });
        let port_input = cx.new(|cx| InputState::new(window, cx).placeholder("端口，如 443"));
        let params_placeholder = if crate::surge::is_mihomo_backend() {
            "例如 cipher=aes-128-gcm, password=..., udp=true"
        } else {
            "例如 encrypt-method=aes-128-gcm, password=..., udp-relay=true"
        };
        let params_input = cx.new(|cx| InputState::new(window, cx).placeholder(params_placeholder));
        let clone_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索订阅节点（如 纽约、香港、1x）…")
        });

        let mut subs = Vec::new();
        for inp in [&name_input, &server_input, &port_input, &params_input, &clone_search] {
            subs.push(cx.subscribe_in(inp, window, |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.error = None;
                    cx.notify();
                }
            }));
        }

        Self {
            open: false,
            editing_old_name: None,
            editing_node_snapshot: None,
            matched_source: None,
            original_masked_params: String::new(),
            protocol: "ss".to_string(),
            name_input,
            server_input,
            port_input,
            params_input,
            edit_params_explicitly: false,
            cloned_params_override: None,
            clone_open: false,
            clone_pin_ip: true,
            clone_loading: false,
            resolving_ip: false,
            clone_search,
            subscription_nodes: Vec::new(),
            confirm_delete: false,
            busy: false,
            error: None,
            note: None,
            _subs: subs,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        cx.notify();
    }

    pub fn set_error(&mut self, err: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(err);
        cx.notify();
    }

    pub fn open_create(
        &mut self,
        local_names: Vec<String>,
        cached_subs: Vec<SubscriptionProxyItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open = true;
        self.editing_old_name = None;
        self.editing_node_snapshot = None;
        self.matched_source = None;
        self.original_masked_params.clear();
        self.protocol = "ss".to_string();
        self.edit_params_explicitly = true;
        self.cloned_params_override = None;
        self.clone_open = true;
        self.clone_pin_ip = false;
        self.confirm_delete = false;
        self.busy = false;
        self.resolving_ip = false;
        self.error = None;
        self.note = None;
        if !cached_subs.is_empty() {
            self.subscription_nodes = cached_subs;
        }

        self.name_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.server_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.port_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.params_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.clone_search
            .update(cx, |i, cx| i.set_value("", window, cx));

        self.load_subscription_nodes(local_names, cx);
        cx.notify();
    }

    pub fn open_edit(
        &mut self,
        node: &LocalProxyNode,
        local_names: Vec<String>,
        cached_subs: Vec<SubscriptionProxyItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open = true;
        self.editing_old_name = Some(node.name.clone());
        self.editing_node_snapshot = Some(node.clone());
        self.original_masked_params = node.masked_params();
        self.protocol = node.protocol.clone();
        self.edit_params_explicitly = false;
        self.cloned_params_override = None;
        self.clone_open = true;
        self.clone_pin_ip = !crate::surge::is_mihomo_backend() && node.is_ip_server();
        self.confirm_delete = false;
        self.busy = false;
        self.resolving_ip = false;
        self.error = None;
        self.note = None;
        if !cached_subs.is_empty() {
            self.subscription_nodes = cached_subs;
        }
        self.matched_source = match_local_proxy_source(node, &self.subscription_nodes);

        self.name_input
            .update(cx, |i, cx| i.set_value(node.name.clone(), window, cx));
        self.server_input
            .update(cx, |i, cx| i.set_value(node.server.clone(), window, cx));
        self.port_input
            .update(cx, |i, cx| i.set_value(node.port.to_string(), window, cx));
        self.params_input
            .update(cx, |i, cx| i.set_value(node.params.clone(), window, cx));
        self.clone_search
            .update(cx, |i, cx| i.set_value("", window, cx));

        self.load_subscription_nodes(local_names, cx);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.open {
            self.open = false;
            self.confirm_delete = false;
            cx.emit(LocalProxyEvent::Closed);
            cx.notify();
        }
    }

    fn load_subscription_nodes(&mut self, local_names: Vec<String>, cx: &mut Context<Self>) {
        self.clone_loading = true;
        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { fetch_subscription_proxies(&local_names) });
        cx.spawn(async move |this, cx| {
            let nodes = task.await;
            let _ = this.update(cx, |modal, cx| {
                modal.clone_loading = false;
                modal.subscription_nodes = nodes;
                if let Some(ref snap) = modal.editing_node_snapshot {
                    if modal.cloned_params_override.is_none() {
                        modal.matched_source =
                            match_local_proxy_source(snap, &modal.subscription_nodes);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn resolve_current_server_to_ip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resolving_ip || self.busy {
            return;
        }
        let server = self.server_input.read(cx).value().trim().to_string();
        if server.is_empty() {
            self.error = Some("请先填写服务器域名".into());
            cx.notify();
            return;
        }
        self.resolving_ip = true;
        self.error = None;
        self.note = None;
        cx.notify();

        let bg = cx.background_executor().clone();
        let task = bg.spawn(async move { resolve_server_to_ipv4(&server) });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |modal, window, cx| {
                modal.resolving_ip = false;
                match res {
                    Ok(ip) => {
                        modal
                            .server_input
                            .update(cx, |i, cx| i.set_value(ip.clone(), window, cx));
                        modal.note = Some(format!("已解析并填入纯 IP：{ip}"));
                    }
                    Err(e) => {
                        modal.error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_cloned_node(
        &mut self,
        item: SubscriptionProxyItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.protocol = item.protocol.clone();
        self.port_input
            .update(cx, |i, cx| i.set_value(item.port.to_string(), window, cx));
        self.params_input
            .update(cx, |i, cx| i.set_value(item.params.clone(), window, cx));
        self.cloned_params_override = Some(item.params.clone());
        self.original_masked_params = crate::surge::proxies::mask_proxy_params(&item.params);
        self.matched_source = Some(LocalProxySourceMatch {
            source_name: item.name.clone(),
            rate_badge: item.rate_badge(),
        });
        if self.editing_old_name.is_none()
            && self.name_input.read(cx).value().trim().is_empty()
        {
            self.name_input
                .update(cx, |i, cx| i.set_value(item.name.clone(), window, cx));
        }
        self.clone_open = false;
        self.error = None;

        if self.clone_pin_ip {
            let server = item.server.clone();
            let node_name = item.name.clone();
            self.server_input
                .update(cx, |i, cx| i.set_value(server.clone(), window, cx));
            self.resolving_ip = true;
            self.note = Some(format!("已克隆「{node_name}」，正在解析真实 IP…"));
            cx.notify();

            let bg = cx.background_executor().clone();
            let task = bg.spawn(async move { resolve_server_to_ipv4(&server) });
            cx.spawn_in(window, async move |this, cx| {
                let res = task.await;
                let _ = this.update_in(cx, |modal, window, cx| {
                    modal.resolving_ip = false;
                    match res {
                        Ok(ip) => {
                            modal
                                .server_input
                                .update(cx, |i, cx| i.set_value(ip.clone(), window, cx));
                            modal.note = Some(format!(
                                "已克隆「{node_name}」并固化为纯 IP：{ip}:{}",
                                item.port
                            ));
                        }
                        Err(e) => {
                            modal.note = Some(format!(
                                "已克隆「{node_name}」（保留原域名，IP 解析失败：{e}）"
                            ));
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        } else {
            self.server_input
                .update(cx, |i, cx| i.set_value(item.server.clone(), window, cx));
            self.note = Some(format!(
                "已克隆「{}」的配置（{}:{}）",
                item.name, item.server, item.port
            ));
            cx.notify();
        }
    }

    fn submit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.resolving_ip {
            return;
        }
        let name = self.name_input.read(cx).value().trim().to_string();
        let server = self.server_input.read(cx).value().trim().to_string();
        let port_str = self.port_input.read(cx).value().trim().to_string();
        let Ok(port) = port_str.parse::<u16>() else {
            self.error = Some("请输入有效的端口号（1–65535）".into());
            cx.notify();
            return;
        };
        if port == 0 {
            self.error = Some("端口号必须在 1–65535 之间".into());
            cx.notify();
            return;
        }
        let params = if self.editing_old_name.is_none() || self.edit_params_explicitly {
            Some(self.params_input.read(cx).value().trim().to_string())
        } else {
            self.cloned_params_override.clone()
        };
        self.error = None;
        self.busy = true;
        cx.emit(LocalProxyEvent::Save {
            old_name: self.editing_old_name.clone(),
            edit: LocalProxyEdit {
                name,
                protocol: self.protocol.clone(),
                server,
                port,
                params,
            },
        });
        cx.notify();
    }
}

impl Render for LocalProxyModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }

        let p = Palette::for_mode(cx.theme().mode.is_dark());
        let mono = cx.theme().mono_font_family.clone();
        let is_edit = self.editing_old_name.is_some();
        let busy = self.busy;
        let resolving = self.resolving_ip;

        let title = if let Some(ref old) = self.editing_old_name {
            format!("编辑本地节点 · {old}")
        } else {
            "新增本地静态节点".to_string()
        };

        let mut protocols: Vec<String> = if crate::surge::is_mihomo_backend() {
            ["ss", "trojan", "vmess", "vless", "hysteria2", "socks5", "http", "snell"]
                .iter()
                .map(|s| (*s).to_string())
                .collect()
        } else {
            COMMON_PROTOCOLS.iter().map(|s| (*s).to_string()).collect()
        };
        if !self.protocol.trim().is_empty()
            && !protocols
                .iter()
                .any(|x| x.eq_ignore_ascii_case(&self.protocol))
        {
            protocols.push(self.protocol.clone());
        }

        let proto_chips = h_flex().w_full().flex_wrap().gap_1p5().children(
            protocols.into_iter().enumerate().map(|(i, proto)| {
                let active = self.protocol.eq_ignore_ascii_case(&proto);
                let label = proto.to_ascii_uppercase();
                h_flex()
                    .id(SharedString::from(format!("lp-proto-{i}")))
                    .test_support()
                    .px_2p5()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(if active { p.accent } else { p.border_strong })
                    .bg(if active { p.accent_soft } else { p.canvas })
                    .text_size(px(11.))
                    .font_family(mono.clone())
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { p.accent } else { p.fg_secondary })
                    .cursor_pointer()
                    .hover(move |s| s.border_color(p.accent).bg(p.accent_soft))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.protocol = proto.clone();
                        this.error = None;
                        cx.notify();
                    }))
                    .child(label)
            }),
        );

        let clone_query = self.clone_search.read(cx).value().trim().to_ascii_lowercase();
        let filtered_subs: Vec<SubscriptionProxyItem> = if self.clone_open {
            self.subscription_nodes
                .iter()
                .filter(|n| {
                    clone_query.is_empty()
                        || n.name.to_ascii_lowercase().contains(&clone_query)
                        || n.server.to_ascii_lowercase().contains(&clone_query)
                        || n.port.to_string().contains(&clone_query)
                })
                .take(40)
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        let current_matched_name = self
            .matched_source
            .as_ref()
            .map(|m| m.source_name.clone());
        let clone_section = v_flex()
            .w_full()
            .rounded_xl()
            .bg(p.surface_subtle)
            .border_1()
            .border_color(p.border)
            .overflow_hidden()
            .child(
                h_flex()
                    .id("lp-clone-toggle")
                    .test_support()
                    .w_full()
                    .px_3()
                    .py_2()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.surface_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.clone_open = !this.clone_open;
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Icon::new(IconName::Copy)
                                    .size(px(12.5))
                                    .text_color(p.accent),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child(if is_edit {
                                        "从订阅节点更换出口"
                                    } else {
                                        "从订阅节点一键克隆"
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(p.fg_muted)
                                    .child(if self.clone_loading {
                                        "加载中…".to_string()
                                    } else {
                                        format!("{} 个可选", self.subscription_nodes.len())
                                    }),
                            ),
                    )
                    .child(
                        Icon::new(if self.clone_open {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .size(px(12.5))
                        .text_color(p.fg_muted),
                    ),
            )
            .when_some(self.matched_source.clone(), |el, m| {
                let badge = m.rate_badge;
                el.child(
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_1p5()
                        .border_t_1()
                        .border_color(p.border)
                        .bg(p.surface)
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(p.fg_muted)
                                .child("当前对应出口："),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.fg)
                                .truncate()
                                .child(m.source_name),
                        )
                        .when_some(badge, |b, (lbl, high)| {
                            b.child(status_pill(
                                if high {
                                    p.warning.opacity(0.16)
                                } else {
                                    p.success.opacity(0.12)
                                },
                                if high { p.warning } else { p.success },
                                lbl,
                            ))
                        }),
                )
            })
            .when(self.clone_open, |el| {
                let pin_ip = self.clone_pin_ip;
                el.child(
                    v_flex()
                        .w_full()
                        .p_3()
                        .gap_2()
                        .border_t_1()
                        .border_color(p.border)
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .h(px(30.))
                                        .px_2()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface)
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Icon::new(IconName::Search)
                                                .size(px(12.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(
                                            div().flex_1().child(
                                                Input::new(&self.clone_search).appearance(false),
                                            ),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .id("lp-clone-pin-ip")
                                        .test_support()
                                        .px_2p5()
                                        .h(px(30.))
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(if pin_ip {
                                            p.accent
                                        } else {
                                            p.border_strong
                                        })
                                        .bg(if pin_ip { p.accent_soft } else { p.surface })
                                        .items_center()
                                        .gap_1()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clone_pin_ip = !this.clone_pin_ip;
                                            cx.notify();
                                        }))
                                        .child(
                                            Icon::new(if pin_ip {
                                                IconName::Check
                                            } else {
                                                IconName::Globe
                                            })
                                            .size(px(11.))
                                            .text_color(if pin_ip {
                                                p.accent
                                            } else {
                                                p.fg_muted
                                            }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if pin_ip {
                                                    p.accent
                                                } else {
                                                    p.fg_secondary
                                                })
                                                .child(if pin_ip {
                                                    "固化为纯 IP"
                                                } else {
                                                    "保留原域名"
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(p.fg_muted)
                                .whitespace_normal()
                                .child({
                                    let is_mihomo = crate::surge::is_mihomo_backend();
                                    match (is_mihomo, pin_ip) {
                                        (true, true) => "已开启固化纯 IP：点选节点时会解析成数字 IP 写死；mihomo 已配置直连节点 DNS，通常建议切回「保留原域名」以自动跟随 IP 变化",
                                        (true, false) => "保留原域名写入：机场换入口 IP 时自动跟随（mihomo 通过直连 proxy-server-nameserver 解析，不会产生 DNS 死循环）",
                                        (false, true) => "已开启固化纯 IP：点选节点时会把域名解析成数字 IP 写入配置（Surge 的 DNS Relay 推荐开启，防止 DoH 解析死循环）",
                                        (false, false) => "保留原域名写入：机场换入口 IP 时自动跟随（普通节点推荐；若是 Surge DNS Relay 请确认已配直连 Host 或开启固化纯 IP）",
                                    }
                                }),
                        )
                        .child(
                            div()
                                .w_full()
                                .max_h(px(128.))
                                .overflow_y_scrollbar()
                                .child(
                                    v_flex()
                                        .w_full()
                                        .gap_1()
                                        .when(filtered_subs.is_empty(), |v| {
                                            v.child(
                                                div()
                                                    .py_3()
                                                    .text_center()
                                                    .text_xs()
                                                    .text_color(p.fg_muted)
                                                    .child("没有匹配的订阅节点"),
                                            )
                                        })
                                        .children(filtered_subs.into_iter().enumerate().map(
                                            |(idx, item)| {
                                                let badge = item.rate_badge();
                                                let proto_lbl = item.protocol.to_ascii_uppercase();
                                                let port_lbl = format!(":{}", item.port);
                                                let name_lbl = item.name.clone();
                                                let is_current_src = current_matched_name
                                                    .as_deref()
                                                    .is_some_and(|cur| cur == item.name);
                                                h_flex()
                                                    .id(SharedString::from(format!(
                                                        "lp-clone-item-{idx}"
                                                    )))
                                                    .test_support()
                                                    .w_full()
                                                    .px_2p5()
                                                    .py_1p5()
                                                    .rounded_lg()
                                                    .bg(if is_current_src {
                                                        p.success.opacity(0.08)
                                                    } else {
                                                        p.surface
                                                    })
                                                    .border_1()
                                                    .border_color(if is_current_src {
                                                        p.success.opacity(0.45)
                                                    } else {
                                                        p.border
                                                    })
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_2()
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.border_color(p.accent)
                                                            .bg(p.accent_soft)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.apply_cloned_node(
                                                                item.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(
                                                        h_flex()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .items_center()
                                                            .gap_1p5()
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(p.fg)
                                                                    .truncate()
                                                                    .child(name_lbl),
                                                            )
                                                            .when(is_current_src, |el| {
                                                                el.child(status_pill(
                                                                    p.success.opacity(0.14),
                                                                    p.success,
                                                                    "当前",
                                                                ))
                                                            })
                                                            .when_some(
                                                                badge,
                                                                |el, (lbl, high)| {
                                                                    el.child(status_pill(
                                                                        if high {
                                                                            p.warning.opacity(0.16)
                                                                        } else {
                                                                            p.success.opacity(0.12)
                                                                        },
                                                                        if high {
                                                                            p.warning
                                                                        } else {
                                                                            p.success
                                                                        },
                                                                        lbl,
                                                                    ))
                                                                },
                                                            ),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .items_center()
                                                            .gap_1()
                                                            .flex_shrink_0()
                                                            .font_family(mono.clone())
                                                            .text_size(px(10.5))
                                                            .text_color(p.fg_muted)
                                                            .child(proto_lbl)
                                                            .child(port_lbl),
                                                    )
                                            },
                                        )),
                                ),
                        ),
                )
            });

        let params_block = v_flex()
            .w_full()
            .gap_1p5()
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
                            .child("附加参数（加密 / 密码 / 混淆）"),
                    )
                    .when(is_edit && !self.edit_params_explicitly, |el| {
                        el.child(
                            div()
                                .id("lp-edit-params-btn")
                                .test_support()
                                .px_2()
                                .py(px(2.))
                                .rounded_md()
                                .text_size(px(11.))
                                .text_color(p.accent)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.accent_soft))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.edit_params_explicitly = true;
                                    cx.notify();
                                }))
                                .child("展开编辑"),
                        )
                    }),
            )
            .child(if is_edit && !self.edit_params_explicitly {
                div()
                    .w_full()
                    .px_2p5()
                    .py_2()
                    .rounded_lg()
                    .bg(p.surface_subtle)
                    .border_1()
                    .border_color(p.border)
                    .font_family(mono.clone())
                    .text_size(px(11.))
                    .text_color(p.fg_muted)
                    .whitespace_normal()
                    .child(if self.original_masked_params.is_empty() {
                        "无附加参数（保持不变）".to_string()
                    } else {
                        format!("{}（密码已脱敏，未展开时原样保留）", self.original_masked_params)
                    })
                    .into_any_element()
            } else {
                h_flex()
                    .w_full()
                    .h(px(34.))
                    .px_2p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(p.border_strong)
                    .bg(p.canvas)
                    .items_center()
                    .child(div().flex_1().child(Input::new(&self.params_input).appearance(false)))
                    .into_any_element()
            });

        let footer = h_flex()
            .w_full()
            .pt_3()
            .border_t_1()
            .border_color(p.border)
            .items_center()
            .justify_between()
            .gap_2()
            .child(if let Some(ref old_name) = self.editing_old_name {
                let del_name = old_name.clone();
                if self.confirm_delete {
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .id("lp-delete-confirm")
                                .test_support()
                                .px_2p5()
                                .h_8()
                                .rounded_lg()
                                .bg(p.danger)
                                .text_color(p.accent_fg)
                                .items_center()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.busy {
                                        return;
                                    }
                                    this.busy = true;
                                    cx.emit(LocalProxyEvent::Delete {
                                        name: del_name.clone(),
                                    });
                                    cx.notify();
                                }))
                                .child("确认删除"),
                        )
                        .child(
                            h_flex()
                                .id("lp-delete-cancel")
                                .px_2()
                                .h_8()
                                .rounded_lg()
                                .items_center()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm_delete = false;
                                    cx.notify();
                                }))
                                .child("取消"),
                        )
                        .into_any_element()
                } else {
                    h_flex()
                        .id("lp-delete-btn")
                        .test_support()
                        .px_2p5()
                        .h_8()
                        .rounded_lg()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(p.danger)
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.danger.opacity(0.10)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.confirm_delete = true;
                            cx.notify();
                        }))
                        .child(Icon::new(IconName::Delete).size(px(12.)))
                        .child("删除节点")
                        .into_any_element()
                }
            } else {
                div().into_any_element()
            })
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .id("lp-cancel-btn")
                            .test_support()
                            .px_3()
                            .h_8()
                            .rounded_lg()
                            .border_1()
                            .border_color(p.border_strong)
                            .bg(p.surface)
                            .items_center()
                            .text_xs()
                            .text_color(p.fg_secondary)
                            .when(!busy, |el| {
                                el.cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover))
                                    .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                            })
                            .child("取消"),
                    )
                    .child(
                        h_flex()
                            .id("lp-save-btn")
                            .test_support()
                            .px_3p5()
                            .h_8()
                            .rounded_lg()
                            .bg(if !busy && !resolving {
                                p.primary_bg()
                            } else {
                                p.surface_subtle.into()
                            })
                            .text_color(if !busy && !resolving {
                                p.accent_fg
                            } else {
                                p.fg_muted
                            })
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(!busy && !resolving, |el| {
                                el.shadow(p.accent_shadows())
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.primary_bg_hover()))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit(window, cx);
                                    }))
                            })
                            .when(busy, |el| {
                                el.child(spinning_icon("lp-save-spin", px(12.), p.fg_muted))
                            })
                            .child(if busy {
                                "保存并校验中…"
                            } else {
                                "保存并重载"
                            }),
                    ),
            );

        let modal = modal_card(px(540.), p)
            .p_5()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.fg_muted)
                                    .child(if crate::surge::is_mihomo_backend() {
                                        "写入主配置 proxies: 段，保存时自动备份并通过 mihomo API 校验重载"
                                    } else {
                                        "写入主配置 [Proxy] 段，保存时自动备份并通过 surge-cli 校验重载"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("lp-close-x")
                            .test_support()
                            .w(px(26.))
                            .h(px(26.))
                            .rounded_lg()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.fg_muted)
                            .when(!busy, |el| {
                                el.cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                    .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                            })
                            .child(Icon::new(IconName::Close).size(px(13.5))),
                    ),
            )
            .child(clone_section)
            .child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("节点名称"),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .h(px(34.))
                            .px_2p5()
                            .rounded_lg()
                            .border_1()
                            .border_color(p.border_strong)
                            .bg(p.canvas)
                            .items_center()
                            .child(div().flex_1().child(Input::new(&self.name_input).appearance(false))),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("协议"),
                    )
                    .child(proto_chips),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_end()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .w_full()
                                    .justify_between()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .child("服务器地址（IP 或域名）"),
                                    )
                                    .child(
                                        h_flex()
                                            .id("lp-resolve-ip-btn")
                                            .test_support()
                                            .px_1p5()
                                            .py(px(1.5))
                                            .rounded_md()
                                            .items_center()
                                            .gap_1()
                                            .text_size(px(10.5))
                                            .text_color(p.accent)
                                            .when(!resolving && !busy, |el| {
                                                el.cursor_pointer()
                                                    .hover(move |s| s.bg(p.accent_soft))
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.resolve_current_server_to_ip(
                                                                window, cx,
                                                            );
                                                        },
                                                    ))
                                            })
                                            .when(resolving, |el| {
                                                el.child(spinning_icon(
                                                    "lp-res-spin",
                                                    px(10.),
                                                    p.accent,
                                                ))
                                            })
                                            .child(if resolving {
                                                "解析中…"
                                            } else {
                                                "解析为纯 IP"
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .h(px(34.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.canvas)
                                    .items_center()
                                    .child(
                                        div().flex_1().child(
                                            Input::new(&self.server_input).appearance(false),
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .w(px(108.))
                            .flex_shrink_0()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child("端口"),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .h(px(34.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.canvas)
                                    .items_center()
                                    .child(
                                        div().flex_1().child(
                                            Input::new(&self.port_input).appearance(false),
                                        ),
                                    ),
                            ),
                    ),
            )
            .child(params_block)
            .when_some(self.note.clone(), |el, note| {
                el.child(notice_banner("lp-note", note, false, p))
            })
            .when_some(self.error.clone(), |el, err| {
                el.child(notice_banner("lp-error", err, true, p))
            })
            .child(footer);

        modal_backdrop("local-proxy-modal-backdrop", p)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close(cx)),
            )
            .child(modal)
            .into_any_element()
    }
}

impl super::SurgePilotApp {
    pub(super) fn open_create_local_proxy_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.is_draft_mode || self.workspace.error.is_some() {
            self.set_status("草稿或只读模式下不能修改本地静态节点", true, cx);
            return;
        }
        let local_names: Vec<String> = self
            .workspace
            .local_proxy_nodes()
            .into_iter()
            .map(|n| n.name)
            .collect();
        let cached = self.groups.subscription_proxies.clone();
        self.local_proxy_modal
            .update(cx, |m, cx| m.open_create(local_names, cached, window, cx));
        cx.notify();
    }

    pub(super) fn open_edit_local_proxy_modal(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.is_draft_mode || self.workspace.error.is_some() {
            self.set_status("草稿或只读模式下不能修改本地静态节点", true, cx);
            return;
        }
        let nodes = self.workspace.local_proxy_nodes();
        let Some(node) = nodes
            .iter()
            .find(|n| n.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            self.set_status(format!("未找到本地静态节点「{name}」"), true, cx);
            return;
        };
        let local_names: Vec<String> = nodes.into_iter().map(|n| n.name).collect();
        let cached = self.groups.subscription_proxies.clone();
        self.local_proxy_modal.update(cx, |m, cx| {
            m.open_edit(&node, local_names, cached, window, cx)
        });
        cx.notify();
    }

    pub(super) fn close_local_proxy_modal(&mut self, cx: &mut Context<Self>) {
        self.local_proxy_modal.update(cx, |m, cx| m.close(cx));
        cx.notify();
    }

    pub(super) fn apply_save_local_proxy(
        &mut self,
        old_name: Option<String>,
        edit: LocalProxyEdit,
        cx: &mut Context<Self>,
    ) {
        if self.groups.local_proxy_applying || self.busy {
            self.local_proxy_modal
                .update(cx, |m, cx| m.set_error("正在应用上一项变更，请稍候".into(), cx));
            return;
        }
        if self.dns.has_draft() {
            self.local_proxy_modal.update(cx, |m, cx| {
                m.set_error("请先保存或放弃 Host 草稿再修改本地节点".into(), cx)
            });
            return;
        }

        let mut candidate = self.workspace.clone();
        let label = edit.name.clone();
        let endpoint = format!("{}:{}", edit.server, edit.port);
        self.groups.local_proxy_applying = true;
        self.busy = true;
        self.status_message = format!("正在备份并保存本地节点「{label}」…").into();
        self.status_is_error = false;
        cx.notify();

        let services = Self::services(cx);
        let task = cx.background_executor().spawn(async move {
            let result = candidate.save_local_proxy(old_name.as_deref(), &edit);
            if result.is_ok() {
                candidate.groups = services.routing.list_policy_groups();
            }
            (candidate, result, services.backups.list_backups())
        });

        cx.spawn(async move |this, cx| {
            let (candidate, result, backups) = task.await;
            let _ = this.update(cx, move |app, cx| {
                app.groups.local_proxy_applying = false;
                app.busy = false;
                app.backups = backups;
                app.backups_panel.invalidate_caches();
                match result {
                    Ok(()) => {
                        app.workspace.sync_subscription_baseline(&candidate);
                        app.saved.sync_subscription_baseline(&candidate);
                        app.saved.groups = candidate.groups.clone();
                        app.ensure_subscription_proxies_loaded(true, cx);
                        app.local_proxy_modal.update(cx, |m, cx| {
                            m.set_busy(false, cx);
                            m.close(cx);
                        });
                        app.set_status(
                            format!(
                                "已保存本地节点「{label}」（{endpoint}）并重载 {}",
                                crate::surge::backend_display_name()
                            ),
                            false,
                            cx,
                        );
                    }
                    Err(reason) => {
                        if candidate.error.is_some() {
                            app.saved.error = candidate.error.clone();
                            app.workspace.error = candidate.error;
                        }
                        app.local_proxy_modal
                            .update(cx, |m, cx| m.set_error(reason.clone(), cx));
                        app.set_status(reason, true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn apply_delete_local_proxy(&mut self, name: String, cx: &mut Context<Self>) {
        if self.groups.local_proxy_applying || self.busy {
            self.local_proxy_modal
                .update(cx, |m, cx| m.set_error("正在应用上一项变更，请稍候".into(), cx));
            return;
        }
        let mut candidate = self.workspace.clone();
        let target = name.clone();
        self.groups.local_proxy_applying = true;
        self.busy = true;
        self.status_message = format!("正在备份并删除本地节点「{name}」…").into();
        self.status_is_error = false;
        cx.notify();

        let services = Self::services(cx);
        let task = cx.background_executor().spawn(async move {
            let result = candidate.delete_local_proxy(&target);
            if result.is_ok() {
                candidate.groups = services.routing.list_policy_groups();
            }
            (candidate, result, services.backups.list_backups())
        });

        cx.spawn(async move |this, cx| {
            let (candidate, result, backups) = task.await;
            let _ = this.update(cx, move |app, cx| {
                app.groups.local_proxy_applying = false;
                app.busy = false;
                app.backups = backups;
                app.backups_panel.invalidate_caches();
                match result {
                    Ok(()) => {
                        app.workspace.sync_subscription_baseline(&candidate);
                        app.saved.sync_subscription_baseline(&candidate);
                        app.saved.groups = candidate.groups.clone();
                        app.ensure_subscription_proxies_loaded(true, cx);
                        app.local_proxy_modal.update(cx, |m, cx| {
                            m.set_busy(false, cx);
                            m.close(cx);
                        });
                        app.set_status(
                            format!(
                                "已删除本地节点「{name}」并重载 {}",
                                crate::surge::backend_display_name()
                            ),
                            false,
                            cx,
                        );
                    }
                    Err(reason) => {
                        if candidate.error.is_some() {
                            app.saved.error = candidate.error.clone();
                            app.workspace.error = candidate.error;
                        }
                        app.local_proxy_modal
                            .update(cx, |m, cx| m.set_error(reason.clone(), cx));
                        app.set_status(reason, true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn select_policy_group_node(
        &mut self,
        group_id: String,
        option: String,
        cx: &mut Context<Self>,
    ) {
        if self.groups.switching_target.is_some() {
            return;
        }
        self.groups.switching_target = Some((group_id.clone(), option.clone()));
        cx.notify();

        let services = Self::services(cx);
        let g = group_id.clone();
        let opt = option.clone();
        let task = cx.background_executor().spawn(async move {
            let res = services.routing.select_group_option(&g, &opt);
            let refreshed = if res.is_ok() {
                Some(services.routing.list_policy_groups())
            } else {
                None
            };
            (res, refreshed)
        });
        cx.spawn(async move |this, cx| {
            let (res, refreshed) = task.await;
            let _ = this.update(cx, move |app, cx| {
                app.groups.switching_target = None;
                match res {
                    Ok(()) => {
                        if let Some(groups) = refreshed {
                            app.workspace.groups = groups.clone();
                            app.saved.groups = groups;
                        } else {
                            for grp in &mut app.workspace.groups {
                                if grp.id == group_id {
                                    grp.selected_node = option.clone();
                                }
                            }
                            app.saved.groups = app.workspace.groups.clone();
                        }
                        app.set_status(
                            format!("已将策略组「{group_id}」切换为「{option}」"),
                            false,
                            cx,
                        );
                    }
                    Err(e) => app.set_status(format!("切换节点失败：{e}"), true, cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn test_single_local_proxy(&mut self, policy_name: String, cx: &mut Context<Self>) {
        if self.groups.testing_policy.is_some() {
            return;
        }
        self.groups.testing_policy = Some(policy_name.clone());
        cx.notify();

        let services = Self::services(cx);
        let p_name = policy_name.clone();
        let task = cx
            .background_executor()
            .spawn(async move { services.routing.test_policy_latency(&p_name) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, move |app, cx| {
                app.groups.testing_policy = None;
                match res {
                    Ok(summary) => {
                        app.groups
                            .policy_latency_results
                            .insert(policy_name.clone(), summary.clone());
                        app.set_status(summary, false, cx);
                    }
                    Err(e) => {
                        app.groups
                            .policy_latency_results
                            .insert(policy_name.clone(), format!("测速失败：{e}"));
                        app.set_status(format!("节点「{policy_name}」测速失败：{e}"), true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn promote_fallback_group_member(
        &mut self,
        group_id: String,
        member_name: String,
        cx: &mut Context<Self>,
    ) {
        if self.groups.local_proxy_applying || self.busy {
            self.set_status("正在应用上一项变更，请稍候", true, cx);
            return;
        }
        if self.workspace.is_draft_mode || self.workspace.error.is_some() {
            self.set_status("草稿或只读模式下不能调整策略组优先级", true, cx);
            return;
        }
        let mut candidate = self.workspace.clone();
        let g = group_id.clone();
        let m = member_name.clone();
        self.groups.local_proxy_applying = true;
        self.busy = true;
        self.status_message = format!("正在将「{member_name}」设为「{group_id}」首选…").into();
        self.status_is_error = false;
        cx.notify();

        let services = Self::services(cx);
        let task = cx.background_executor().spawn(async move {
            let result = candidate.promote_policy_group_member(&g, &m);
            if result.is_ok() {
                let _ = services.routing.test_group_latency(&g);
                candidate.groups = services.routing.list_policy_groups();
            }
            (candidate, result, services.backups.list_backups())
        });
        cx.spawn(async move |this, cx| {
            let (candidate, result, backups) = task.await;
            let _ = this.update(cx, move |app, cx| {
                app.groups.local_proxy_applying = false;
                app.busy = false;
                app.backups = backups;
                app.backups_panel.invalidate_caches();
                match result {
                    Ok(()) => {
                        app.workspace.sync_subscription_baseline(&candidate);
                        app.saved.sync_subscription_baseline(&candidate);
                        app.saved.groups = candidate.groups.clone();
                        app.set_status(
                            format!(
                                "已将「{member_name}」设为「{group_id}」首选并重载 {}",
                                crate::surge::backend_display_name()
                            ),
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
}
