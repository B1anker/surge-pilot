mod dns;
use crate::surge::{
    AppTrafficGroup, BackupEntry, ChangeItem, ExternalResource, OverrideRule, PolicyGroup,
    RouteExplain, RuleType, SERVICE_BUNDLES, SurgeWorkspace, create_surge_backup,
    explain_domain_via_cli, fetch_external_resources, fetch_live_traffic, has_surge_cli,
    list_backups, normalize_input, test_policy_group_latency, update_all_external_resources,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    theme::{Theme, ThemeMode},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon_128.png");

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveView {
    Routes,
    Dns,
    LiveTraffic,
    Subscriptions,
    Groups,
    Diagnostics,
    ChangesAndBackups,
    FinalConfig,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RuleKindFilter {
    All,
    AppsOnly,
    DomainsOnly,
}

pub struct SurgePilotApp {
    dns: dns::Panel,
    workspace: SurgeWorkspace,
    saved: SurgeWorkspace,
    busy: bool,
    active_view: ActiveView,
    search_input: Entity<InputState>,
    diag_input: Entity<InputState>,
    new_rule_type: RuleType,
    filter_group_id: Option<String>,
    kind_filter: RuleKindFilter,
    editing_rule_id: Option<u64>,
    selected_bundle_id: Option<&'static str>,
    expanded_group_nodes: Option<String>,
    group_latency_results: HashMap<String, String>,
    live_traffic: Vec<AppTrafficGroup>,
    external_resources: Vec<ExternalResource>,
    backups: Vec<BackupEntry>,
    diag_history: Vec<RouteExplain>,
    show_source_code: bool,
    show_private_links: bool,
    status_message: SharedString,
    status_is_error: bool,
    is_dark: bool,
    surge_cli_ready: bool,
    app_icon: Arc<Image>,
    _subscriptions: Vec<Subscription>,
}

impl SurgePilotApp {
    pub fn new(workspace: SurgeWorkspace, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let surge_cli_ready = has_surge_cli();
        let live_traffic = if surge_cli_ready {
            fetch_live_traffic()
        } else {
            Vec::new()
        };
        let external_resources = fetch_external_resources(&workspace.active_profile_name);
        let backups = list_backups();

        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入域名或粘贴网址，按回车查看线上规则")
        });
        let diag_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(
                "输入要诊断的域名或完整网址，如 github.com、claude.ai、https://openai.com...",
            )
        });

        let sub1 = cx.subscribe_in(&search_input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.editing_rule_id = None;
                let text = this.search_input.read(cx).value();
                let t = text.trim();
                if !t.is_empty() {
                    if !t.contains('.') && t.chars().next().is_some_and(|c| c.is_uppercase()) {
                        this.new_rule_type = RuleType::ProcessName;
                    } else if t.contains('.') && this.new_rule_type == RuleType::ProcessName {
                        this.new_rule_type = RuleType::DomainSuffix;
                    }
                }
                if !this.new_rule_type.is_app() && this.new_rule_type != RuleType::DomainKeyword {
                    let host = normalize_input(t, RuleType::Domain);
                    if let Some(rule) = this.workspace.rules.iter().find(|r| {
                        matches!(r.rule_type, RuleType::Domain | RuleType::DomainSuffix)
                            && r.value.eq_ignore_ascii_case(&host)
                    }) {
                        this.new_rule_type = rule.rule_type;
                    } else if t.is_empty() {
                        this.new_rule_type = RuleType::DomainSuffix;
                    }
                }
                cx.notify();
            }
            if matches!(ev, InputEvent::PressEnter { .. }) && !this.new_rule_type.is_app() {
                let query = this.search_input.read(cx).value().to_string();
                this.run_diagnostics_for(&query, cx);
            }
        });

        let sub2 = cx.subscribe_in(&diag_input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.run_diagnostics_from_input(cx);
            }
        });

        let (dns, dns_sub) = dns::Panel::new(window, cx);
        let blocked = workspace.error.is_some();
        let status_message = workspace.error.clone().unwrap_or_else(|| {
            if !workspace.is_draft_mode {
                return format!(
                    "正式模式 · {} 条规则 · 修改前自动备份",
                    workspace.rules.len()
                );
            }
            format!(
                "草稿预览模式：已加载 {} 条规则 · 备份 {} 份 · 未修改 Surge 线上流量",
                workspace.rules.len(),
                backups.len()
            )
        });

        Self {
            dns,
            saved: workspace.clone(),
            busy: false,
            workspace,
            active_view: if std::env::args().any(|s| s == "--hosts") {
                ActiveView::Dns
            } else {
                ActiveView::Routes
            },
            search_input,
            diag_input,
            new_rule_type: RuleType::DomainSuffix,
            filter_group_id: None,
            kind_filter: RuleKindFilter::All,
            editing_rule_id: None,
            selected_bundle_id: None,
            expanded_group_nodes: None,
            group_latency_results: HashMap::new(),
            live_traffic,
            external_resources,
            backups,
            diag_history: Vec::new(),
            show_source_code: false,
            show_private_links: false,
            status_message: status_message.into(),
            status_is_error: blocked,
            is_dark: false,
            surge_cli_ready,
            app_icon: Arc::new(Image::from_bytes(ImageFormat::Png, APP_ICON_PNG.to_vec())),
            _subscriptions: vec![sub1, sub2, dns_sub],
        }
    }

    fn set_status(&mut self, msg: impl Into<SharedString>, is_error: bool, cx: &mut Context<Self>) {
        self.status_message = msg.into();
        self.status_is_error = is_error;
        cx.notify();
    }

    fn persist_change(&mut self, action: String, cx: &mut Context<Self>) {
        if self.busy || self.workspace.error.is_some() {
            self.workspace = self.saved.clone();
            self.set_status(
                self.workspace
                    .error
                    .clone()
                    .unwrap_or("正在应用上一项，请稍后重试".into()),
                true,
                cx,
            );
            return;
        }
        if self.saved.rules == self.workspace.rules {
            self.workspace = self.saved.clone();
            self.set_status("规则未变化", false, cx);
            return;
        }
        if self.workspace.is_draft_mode {
            match self.workspace.save_draft_only() {
                Ok(()) => {
                    self.saved = self.workspace.clone();
                    self.set_status(format!("{action} · 仅保存草稿"), false, cx);
                }
                Err(e) => {
                    self.workspace = self.saved.clone();
                    self.set_status(e, true, cx);
                }
            }
            return;
        }
        let mut candidate = std::mem::replace(&mut self.workspace, self.saved.clone());
        let before = self.saved.rules.clone();
        self.busy = true;
        self.set_status("正在备份、应用并核对 Surge 规则…", false, cx);
        let task = cx.background_executor().spawn(async move {
            let result = candidate.publish(&before);
            (candidate, result, list_backups())
        });
        cx.spawn(async move |this, cx| {
            let (candidate, result, backups) = task.await;
            let _ = this.update(cx, move |app, cx| {
                app.busy = false;
                app.backups = backups;
                match result {
                    Ok(routes) => {
                        app.workspace = candidate;
                        app.saved = app.workspace.clone();
                        app.diag_history.clear();
                        let detail = routes
                            .first()
                            .map(|r| format!(" · {} → {}", r.query, r.final_node))
                            .unwrap_or_else(|| " · 配置已读回".into());
                        app.diag_history = routes;
                        app.set_status(format!("{action}{detail}"), false, cx);
                    }
                    Err(e) => {
                        app.workspace.error = candidate.error.clone();
                        app.saved = app.workspace.clone();
                        app.set_status(format!("应用失败 · {e}"), true, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn refresh_live_traffic(&mut self, cx: &mut Context<Self>) {
        self.live_traffic = fetch_live_traffic();
        self.set_status(
            format!(
                "已拉取最近活跃的 {} 个 App 连接记录",
                self.live_traffic.len()
            ),
            false,
            cx,
        );
    }

    fn refresh_external_resources(&mut self, cx: &mut Context<Self>) {
        match update_all_external_resources() {
            Ok(msg) => {
                self.external_resources =
                    fetch_external_resources(&self.workspace.active_profile_name);
                self.set_status(msg, false, cx);
            }
            Err(e) => {
                self.set_status(format!("更新订阅/规则集失败: {e}"), true, cx);
            }
        }
    }

    fn run_group_latency_test(&mut self, group_id: String, cx: &mut Context<Self>) {
        match test_policy_group_latency(&group_id) {
            Ok(res) => {
                self.group_latency_results
                    .insert(group_id.clone(), res.clone());
                self.set_status(format!("策略组「{group_id}」测速完成：{res}"), false, cx);
            }
            Err(e) => {
                self.group_latency_results
                    .insert(group_id.clone(), format!("测速失败: {e}"));
                self.set_status(format!("策略组「{group_id}」测速失败: {e}"), true, cx);
            }
        }
    }

    fn run_diagnostics_for(&mut self, domain: &str, cx: &mut Context<Self>) {
        let clean = normalize_input(domain, RuleType::DomainSuffix);
        if clean.is_empty() {
            return;
        }
        match explain_domain_via_cli(&clean) {
            Ok(res) => {
                let node = res.final_node.clone();
                self.diag_history.retain(|d| d.query != res.query);
                self.diag_history.insert(0, res);
                self.diag_history.truncate(10);
                self.set_status(format!("诊断完成：{clean} → {node}"), false, cx);
            }
            Err(e) => {
                self.set_status(format!("诊断失败: {e}"), true, cx);
            }
        }
    }

    fn run_diagnostics_from_input(&mut self, cx: &mut Context<Self>) {
        let q = self.diag_input.read(cx).value().trim().to_string();
        if !q.is_empty() {
            self.run_diagnostics_for(&q, cx);
        }
    }

    fn create_backup_now(&mut self, cx: &mut Context<Self>) {
        match create_surge_backup() {
            Ok(name) => {
                self.backups = list_backups();
                self.set_status(format!("已创建新快照备份：{name}"), false, cx);
            }
            Err(e) => {
                self.set_status(format!("创建备份失败: {e}"), true, cx);
            }
        }
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_dark = !self.is_dark;
        let mode = if self.is_dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, Some(window), cx);
        cx.notify();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        if self.active_view == ActiveView::Dns {
            self.host_undo(cx);
            return;
        }
        if self.workspace.undo() {
            self.persist_change("已撤销上一步改动".to_string(), cx);
        }
    }

    fn copy_rules(&mut self, cx: &mut Context<Self>) {
        if self.workspace.error.is_some() {
            return;
        }
        let content = self.workspace.render_rules(false);
        cx.write_to_clipboard(ClipboardItem::new_string(content));
        self.set_status("已复制完整 [Rule]，含私有规则源，请勿分享", false, cx);
    }

    fn copy_final_config(&mut self, cx: &mut Context<Self>) {
        let content = self.workspace.render_final_config(false);
        if content.is_empty() {
            self.set_status("最终配置不可用，请检查配置状态", true, cx);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(content));
        self.set_status(
            "已复制完整最终配置（含私有链接与节点凭据），请勿分享",
            false,
            cx,
        );
    }

    fn assign_query_to_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        let raw = self.search_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            return;
        }
        let rt = self.new_rule_type;
        let clean = self.workspace.upsert_rule(&raw, rt, &group_id, "");
        if clean.is_empty() {
            return;
        }
        self.filter_group_id = None;
        self.kind_filter = RuleKindFilter::All;
        let label = self.workspace.group_label(&group_id);
        self.persist_change(format!("已将 {clean} 归入「{label}」"), cx);
    }

    fn assign_direct(
        &mut self,
        value: String,
        rt: RuleType,
        group_id: String,
        note: String,
        cx: &mut Context<Self>,
    ) {
        let rt =
            if rt == RuleType::DomainSuffix
                && self.workspace.rules.iter().any(|r| {
                    r.rule_type == RuleType::Domain && r.value.eq_ignore_ascii_case(&value)
                })
            {
                RuleType::Domain
            } else {
                rt
            };
        let clean = self.workspace.upsert_rule(&value, rt, &group_id, &note);
        if clean.is_empty() {
            return;
        }
        let label = self.workspace.group_label(&group_id);
        self.persist_change(format!("已将 {clean} 归入「{label}」"), cx);
    }

    fn apply_bundle(&mut self, bundle_id: &'static str, group_id: String, cx: &mut Context<Self>) {
        if let Some(bundle) = SERVICE_BUNDLES.iter().find(|b| b.id == bundle_id) {
            self.workspace.apply_bundle(bundle, &group_id);
            self.selected_bundle_id = None;
            let label = self.workspace.group_label(&group_id);
            self.persist_change(
                format!(
                    "已将「{}」({} 条规则) 整包归入「{label}」",
                    bundle.name,
                    bundle.rules.len()
                ),
                cx,
            );
        }
    }

    fn move_rule(&mut self, rule_id: u64, group_id: String, cx: &mut Context<Self>) {
        if let Some(val) = self.workspace.move_rule(rule_id, &group_id) {
            self.editing_rule_id = None;
            let label = self.workspace.group_label(&group_id);
            self.persist_change(format!("已将 {val} 切换至「{label}」"), cx);
        }
    }

    fn toggle_rule(&mut self, rule_id: u64, cx: &mut Context<Self>) {
        if let Some((val, enabled)) = self.workspace.toggle_rule(rule_id) {
            let state = if enabled { "启用" } else { "暂停" };
            self.persist_change(format!("规则 {val} 已{state}"), cx);
        }
    }

    fn delete_rule(&mut self, rule_id: u64, cx: &mut Context<Self>) {
        if let Some(val) = self.workspace.delete_rule(rule_id) {
            if self.editing_rule_id == Some(rule_id) {
                self.editing_rule_id = None;
            }
            self.persist_change(format!("已移除 {val}"), cx);
        }
    }

    // -------------------------------------------------------------------------
    // Clean 6-Module Sidebar (No redundant group filter clutter!)
    // -------------------------------------------------------------------------
    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar_bg = cx.theme().sidebar;
        let sidebar_border = cx.theme().sidebar_border;
        let sidebar_fg = cx.theme().sidebar_foreground;
        let sidebar_accent = cx.theme().sidebar_accent;
        let sidebar_accent_fg = cx.theme().sidebar_accent_foreground;
        let primary = cx.theme().primary;
        let muted = cx.theme().muted_foreground;
        let success = cx.theme().success;
        let warning = cx.theme().warning;
        let secondary = cx.theme().secondary;

        let active_rule_count = self.workspace.rules.iter().filter(|r| r.enabled).count();
        let changes_count = self.workspace.compute_changes().len();

        let nav_items: [(ActiveView, &str, IconName, Option<String>); 8] = [
            (
                ActiveView::Routes,
                "我的路由",
                IconName::Search,
                Some(active_rule_count.to_string()),
            ),
            (
                ActiveView::LiveTraffic,
                "实时流量",
                IconName::Globe,
                Some(self.live_traffic.len().to_string()),
            ),
            (
                ActiveView::Subscriptions,
                "机场与订阅",
                IconName::Replace,
                Some(self.external_resources.len().to_string()),
            ),
            (
                ActiveView::Groups,
                "策略组与测速",
                IconName::LayoutDashboard,
                Some(self.workspace.groups.len().to_string()),
            ),
            (ActiveView::Dns, "DNS 与 Host", IconName::Globe, None),
            (ActiveView::Diagnostics, "路由诊断", IconName::Info, None),
            (
                ActiveView::ChangesAndBackups,
                "变更与备份",
                IconName::File,
                if changes_count > 0 {
                    Some(format!("+{changes_count}"))
                } else {
                    Some(self.backups.len().to_string())
                },
            ),
            (
                ActiveView::FinalConfig,
                "最终配置",
                IconName::FileText,
                None,
            ),
        ];

        let nav_elements: Vec<_> = nav_items
            .into_iter()
            .map(|(view, title, icon_name, badge)| {
                let is_active = self.active_view == view;
                h_flex()
                    .id(SharedString::from(format!("nav-{title}")))
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .when(is_active, |el| {
                        el.bg(sidebar_accent)
                            .text_color(sidebar_accent_fg)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!is_active, |el| {
                        el.text_color(sidebar_fg)
                            .hover(move |s| s.bg(sidebar_accent.opacity(0.65)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active_view = view;
                        if view == ActiveView::LiveTraffic && this.live_traffic.is_empty() {
                            this.live_traffic = fetch_live_traffic();
                        }
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .child(Icon::new(icon_name).size(px(15.)).text_color(if is_active {
                                primary
                            } else {
                                muted
                            }))
                            .child(div().text_sm().child(title)),
                    )
                    .when_some(badge, |el, b| {
                        el.child(
                            div()
                                .text_xs()
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .bg(if is_active {
                                    primary.opacity(0.14)
                                } else {
                                    secondary
                                })
                                .text_color(if is_active { primary } else { muted })
                                .child(b),
                        )
                    })
            })
            .collect();

        v_flex()
            .w(px(224.))
            .h_full()
            .flex_shrink_0()
            .bg(sidebar_bg)
            .border_r_1()
            .border_color(sidebar_border)
            .justify_between()
            .child(
                v_flex()
                    .p_3()
                    .gap_5()
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                h_flex()
                                    .px_1p5()
                                    .pt_1()
                                    .items_center()
                                    .gap_2p5()
                                    .child(
                                        img(self.app_icon.clone())
                                            .w(px(36.))
                                            .h(px(36.))
                                            .rounded_lg()
                                            .flex_shrink_0(),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_0p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(sidebar_fg)
                                                    .child("Surge Pilot"),
                                            )
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .w(px(6.))
                                                            .h(px(6.))
                                                            .rounded_full()
                                                            .bg(success),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(muted)
                                                            .truncate()
                                                            .child(
                                                                self.workspace
                                                                    .active_profile_name
                                                                    .clone(),
                                                            ),
                                                    ),
                                            ),
                                    ),
                            )
                            .map(|el| {
                                el.child(
                                    h_flex()
                                        .mx_1()
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded_lg()
                                        .bg(warning.opacity(0.14))
                                        .items_center()
                                        .gap_1p5()
                                        .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(warning))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(warning)
                                                .child(if self.workspace.error.is_some() {
                                                    "只读 · 请检查配置"
                                                } else if self.workspace.is_draft_mode {
                                                    "仅草稿 · 未切线上"
                                                } else if self.busy {
                                                    "正在应用…"
                                                } else {
                                                    if self.workspace.detached() {
                                                        "独立规则 · 修改即生效"
                                                    } else {
                                                        "正式模式 · 修改即生效"
                                                    }
                                                }),
                                        ),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .px_3()
                                    .pb_1()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(muted)
                                    .child("功能导航"),
                            )
                            .children(nav_elements),
                    ),
            )
            .child(
                h_flex()
                    .p_3()
                    .justify_between()
                    .items_center()
                    .border_t_1()
                    .border_color(sidebar_border)
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(if self.surge_cli_ready {
                                "surge-cli 已连接"
                            } else {
                                "离线模式"
                            }),
                    )
                    .child(
                        h_flex()
                            .id("sb-toggle-theme")
                            .px_2()
                            .py_1p5()
                            .rounded_lg()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(muted)
                            .hover(move |s| s.bg(sidebar_accent).text_color(sidebar_fg))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_theme(window, cx)),
                            )
                            .child(
                                Icon::new(if self.is_dark {
                                    IconName::Sun
                                } else {
                                    IconName::Moon
                                })
                                .size(px(14.)),
                            )
                            .child(if self.is_dark { "浅色" } else { "深色" }),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // Top Toolbar
    // -------------------------------------------------------------------------
    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let bg = cx.theme().background;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let secondary = cx.theme().secondary;
        let secondary_hover = cx.theme().secondary_hover;
        let primary = cx.theme().primary;
        let primary_fg = cx.theme().primary_foreground;
        let primary_hover = cx.theme().primary_hover;

        let undo_len = if self.active_view == ActiveView::Dns {
            self.dns.history.len()
        } else {
            self.workspace.history.len()
        };

        let (title, subtitle) = match self.active_view {
            ActiveView::Dns => (
                "DNS 与 Host",
                "本地记录独立保存 · 远程映射由 Surge 同步".to_string(),
            ),
            ActiveView::Routes => (
                "我的路由",
                format!(
                    "{} 条可编辑规则 · 选组修改规则，可撤销",
                    self.workspace.rules.len()
                ),
            ),
            ActiveView::LiveTraffic => (
                "实时流量（按 App 聚合）",
                "查看此刻联网的 App 与域名，零打字直接归入策略组".to_string(),
            ),
            ActiveView::Subscriptions => (
                "机场与订阅管理",
                format!(
                    "管理「{}」引用的机场节点订阅与外部规则集",
                    self.workspace.active_profile_name
                ),
            ),
            ActiveView::Groups => (
                "策略组与延迟测试",
                "查看每个策略组当前选中节点，并支持调用 Surge 实时测速".to_string(),
            ),
            ActiveView::Diagnostics => (
                "路由诊断",
                "输入任意域名或网址，查看 Surge 真实命中的规则、策略组和落地节点".to_string(),
            ),
            ActiveView::ChangesAndBackups => (
                "本次变更与备份",
                "修改切线上前先看 Diff 影响范围，随时创建或查阅配置快照备份".to_string(),
            ),
            ActiveView::FinalConfig => (
                "最终配置",
                if self.show_private_links {
                    "展开引用并合并本地模块规则后的完整配置 · 正在显示私有链接与凭据".to_string()
                } else {
                    "展开引用并合并本地模块规则后的完整配置 · 私有链接与凭据已打码".to_string()
                },
            ),
        };

        h_flex()
            .w_full()
            .flex_shrink_0()
            .px_6()
            .py_3p5()
            .justify_between()
            .items_center()
            .bg(bg)
            .border_b_1()
            .border_color(border)
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(title),
                    )
                    .child(div().text_xs().text_color(muted).child(subtitle)),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .when(self.active_view == ActiveView::LiveTraffic, |el| {
                        el.child(
                            h_flex()
                                .id("tb-refresh-traffic")
                                .px_3()
                                .py_1p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(border)
                                .bg(bg)
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .text_color(fg)
                                .cursor_pointer()
                                .hover(move |s| s.bg(secondary_hover).border_color(primary))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_live_traffic(cx);
                                }))
                                .child(Icon::new(IconName::Replace).size(px(13.)))
                                .child("刷新实时请求"),
                        )
                    })
                    .when(self.active_view == ActiveView::Subscriptions, |el| {
                        el.child(
                            h_flex()
                                .id("tb-update-ext")
                                .px_3()
                                .py_1p5()
                                .rounded_lg()
                                .bg(primary)
                                .text_color(primary_fg)
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .hover(move |s| s.bg(primary_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_external_resources(cx);
                                }))
                                .child(
                                    Icon::new(IconName::Replace)
                                        .size(px(13.))
                                        .text_color(primary_fg),
                                )
                                .child("更新全部外部资源"),
                        )
                    })
                    .when(self.active_view == ActiveView::ChangesAndBackups, |el| {
                        el.child(
                            h_flex()
                                .id("tb-new-backup")
                                .px_3()
                                .py_1p5()
                                .rounded_lg()
                                .bg(primary)
                                .text_color(primary_fg)
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .hover(move |s| s.bg(primary_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.create_backup_now(cx);
                                }))
                                .child(
                                    Icon::new(IconName::Check)
                                        .size(px(13.))
                                        .text_color(primary_fg),
                                )
                                .child("立即创建备份"),
                        )
                    })
                    .child(
                        h_flex()
                            .id("tb-undo")
                            .px_3()
                            .py_1p5()
                            .rounded_lg()
                            .border_1()
                            .border_color(border)
                            .bg(secondary.opacity(0.6))
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .when(undo_len > 0, |el| {
                                el.cursor_pointer()
                                    .text_color(fg)
                                    .hover(move |s| s.bg(secondary_hover))
                                    .on_click(cx.listener(|this, _, _, cx| this.undo(cx)))
                            })
                            .when(undo_len == 0, |el| el.opacity(0.4).text_color(muted))
                            .child(Icon::new(IconName::Undo).size(px(13.)))
                            .child(if undo_len > 0 {
                                format!("撤销 ({undo_len})")
                            } else {
                                "撤销".to_string()
                            }),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // View 1: Routes (with inline Policy Group filter bar + real scrollbar!)
    // -------------------------------------------------------------------------
    fn render_routes_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let bg = cx.theme().background;
        let fg = cx.theme().foreground;
        let secondary = cx.theme().secondary;
        let secondary_hover = cx.theme().secondary_hover;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let primary_fg = cx.theme().primary_foreground;
        let primary_hover = cx.theme().primary_hover;
        let success = cx.theme().success;

        let raw_query = self.search_input.read(cx).value().trim().to_string();
        let clean_query = normalize_input(&raw_query, self.new_rule_type);
        let current_override = self
            .workspace
            .find_active_override(&clean_query, self.new_rule_type)
            .cloned();

        // Segmented control for RuleType
        let type_segments: Vec<_> = [
            RuleType::DomainSuffix,
            RuleType::Domain,
            RuleType::DomainKeyword,
            RuleType::ProcessName,
        ]
        .into_iter()
        .map(|rt| {
            let active = self.new_rule_type == rt;
            div()
                .id(SharedString::from(format!("seg-{}", rt.as_surge_keyword())))
                .px_2p5()
                .py_1()
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .when(active, |el| {
                    el.bg(bg)
                        .text_color(fg)
                        .font_weight(FontWeight::MEDIUM)
                        .shadow_sm()
                })
                .when(!active, |el| {
                    el.text_color(muted)
                        .hover(move |s| s.text_color(fg).bg(bg.opacity(0.5)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.new_rule_type = rt;
                    cx.notify();
                }))
                .child(rt.short_label())
        })
        .collect();

        // Service Bundles Strip
        let bundle_chips: Vec<_> = SERVICE_BUNDLES
            .iter()
            .map(|b| {
                let active = self.selected_bundle_id == Some(b.id);
                let bid = b.id;
                div()
                    .id(SharedString::from(format!("bundle-{bid}")))
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .border_1()
                    .text_xs()
                    .cursor_pointer()
                    .when(active, |el| {
                        el.bg(primary)
                            .border_color(primary)
                            .text_color(primary_fg)
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!active, |el| {
                        el.bg(secondary.opacity(0.5))
                            .border_color(border)
                            .text_color(muted)
                            .hover(move |s| {
                                s.bg(secondary_hover).text_color(fg).border_color(primary)
                            })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_bundle_id = if this.selected_bundle_id == Some(bid) {
                            None
                        } else {
                            Some(bid)
                        };
                        cx.notify();
                    }))
                    .child(b.name)
            })
            .collect();

        let bundle_drawer = self.selected_bundle_id.and_then(|bid| {
            let bundle = SERVICE_BUNDLES.iter().find(|b| b.id == bid)?;
            let pills: Vec<_> = self
                .workspace
                .groups
                .iter()
                .map(|g| {
                    let gid = g.id.clone();
                    div()
                        .id(SharedString::from(format!("b-assign-{bid}-{}", g.id)))
                        .px_2p5()
                        .py_1()
                        .rounded_lg()
                        .border_1()
                        .border_color(border)
                        .bg(bg)
                        .text_xs()
                        .text_color(fg)
                        .cursor_pointer()
                        .hover(move |s| s.bg(primary).border_color(primary).text_color(primary_fg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_bundle(bid, gid.clone(), cx);
                        }))
                        .child(g.label.clone())
                })
                .collect();

            Some(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_3p5()
                    .gap_2p5()
                    .rounded_xl()
                    .bg(secondary.opacity(0.45))
                    .border_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(fg)
                                            .child(format!("一键归类：{}", bundle.name)),
                                    )
                                    .child(div().text_xs().text_color(muted).child(format!(
                                        "包含 {} 条规则：{}",
                                        bundle.rules.len(),
                                        bundle.desc
                                    ))),
                            )
                            .child(
                                div()
                                    .id("close-bundle")
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .text_xs()
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(secondary_hover).text_color(fg))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.selected_bundle_id = None;
                                        cx.notify();
                                    }))
                                    .child("收起"),
                            ),
                    )
                    .child(h_flex().flex_wrap().gap_1p5().children(pills)),
            )
        });

        let query_for_test = clean_query.clone();
        let last = self.diag_history.iter().find(|r| r.query == clean_query);
        let live = last
            .map(|r| format!("线上解析　{} → {}", r.policy_group, r.final_node))
            .unwrap_or_else(|| "查看当前生效的策略与节点".into());
        let lookup_card = if !clean_query.is_empty() {
            let matched_group_id = current_override.as_ref().map(|r| r.group.clone());
            let group_pills: Vec<_> = self
                .workspace
                .groups
                .iter()
                .map(|g| {
                    let is_selected = matched_group_id.as_deref() == Some(g.id.as_str());
                    let gid = g.id.clone();
                    h_flex()
                        .id(SharedString::from(format!("assign-{}", g.id)))
                        .px_2p5()
                        .py_1()
                        .rounded_lg()
                        .border_1()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .cursor_pointer()
                        .when(is_selected, |el| {
                            el.bg(primary)
                                .border_color(primary)
                                .text_color(primary_fg)
                                .font_weight(FontWeight::MEDIUM)
                                .hover(move |s| s.bg(primary_hover))
                        })
                        .when(!is_selected, |el| {
                            el.bg(bg)
                                .border_color(border)
                                .text_color(fg)
                                .hover(move |s| s.bg(secondary_hover).border_color(primary))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.assign_query_to_group(gid.clone(), cx);
                        }))
                        .child(g.label.clone())
                        .when(is_selected && !g.selected_node.is_empty(), |el| {
                            el.child(g.selected_node.clone())
                        })
                        .when(is_selected, |el| {
                            el.child(
                                Icon::new(IconName::Check)
                                    .size(px(12.))
                                    .text_color(primary_fg),
                            )
                        })
                })
                .collect();

            Some(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_3p5()
                    .gap_2p5()
                    .rounded_xl()
                    .bg(secondary.opacity(0.4))
                    .border_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(clean_query.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(if current_override.is_some() {
                                        success.opacity(0.15)
                                    } else {
                                        secondary
                                    })
                                    .text_color(if current_override.is_some() {
                                        success
                                    } else {
                                        muted
                                    })
                                    .child(if let Some(ref r) = current_override {
                                        format!(
                                            "规则 · {} → {}",
                                            r.value,
                                            self.workspace.group_label(&r.group)
                                        )
                                    } else {
                                        "尚无匹配 · 选组添加".to_string()
                                    }),
                            ),
                    )
                    .when(!self.new_rule_type.is_app(), |el| {
                        el.child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .justify_between()
                                .child(div().text_xs().text_color(muted).child(live))
                                .child(
                                    div()
                                        .id("check-route")
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(primary)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.run_diagnostics_for(&query_for_test, cx)
                                        }))
                                        .child("查线上规则 ↵"),
                                ),
                        )
                    })
                    .child(h_flex().flex_wrap().gap_1p5().children(group_pills)),
            )
        } else {
            None
        };

        // Inline Policy Group Filter Bar (moved from sidebar into the Routes page!)
        let mut group_filter_pills: Vec<AnyElement> = Vec::new();
        let all_sel = self.filter_group_id.is_none();
        group_filter_pills.push(
            div()
                .id("rf-all")
                .px_2p5()
                .py_1()
                .rounded_lg()
                .border_1()
                .text_xs()
                .cursor_pointer()
                .when(all_sel, |el| {
                    el.bg(primary)
                        .border_color(primary)
                        .text_color(primary_fg)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!all_sel, |el| {
                    el.bg(bg)
                        .border_color(border)
                        .text_color(muted)
                        .hover(move |s| s.bg(secondary_hover).text_color(fg))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.filter_group_id = None;
                    cx.notify();
                }))
                .child(format!("全部 ({})", self.workspace.rules.len()))
                .into_any_element(),
        );

        for (idx, g) in self.workspace.groups.iter().enumerate() {
            let cnt = self
                .workspace
                .rules
                .iter()
                .filter(|r| r.group == g.id)
                .count();
            let sel = self.filter_group_id.as_deref() == Some(g.id.as_str());
            let gid = g.id.clone();
            group_filter_pills.push(
                div()
                    .id(SharedString::from(format!("rf-grp-{idx}")))
                    .px_2p5()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .text_xs()
                    .cursor_pointer()
                    .when(sel, |el| {
                        el.bg(primary)
                            .border_color(primary)
                            .text_color(primary_fg)
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!sel, |el| {
                        el.bg(bg)
                            .border_color(border)
                            .text_color(if cnt > 0 { fg } else { muted })
                            .hover(move |s| s.bg(secondary_hover).border_color(primary))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filter_group_id =
                            if this.filter_group_id.as_deref() == Some(gid.as_str()) {
                                None
                            } else {
                                Some(gid.clone())
                            };
                        cx.notify();
                    }))
                    .child(format!("{} ({cnt})", g.label))
                    .into_any_element(),
            );
        }

        let q_lower = if clean_query.is_empty() {
            raw_query.to_lowercase()
        } else {
            clean_query.to_lowercase()
        };
        let filtered_rules: Vec<&OverrideRule> = self
            .workspace
            .rules
            .iter()
            .filter(|r| {
                if let Some(ref gid) = self.filter_group_id {
                    if r.group != *gid {
                        return false;
                    }
                }
                match self.kind_filter {
                    RuleKindFilter::AppsOnly if !r.rule_type.is_app() => return false,
                    RuleKindFilter::DomainsOnly if r.rule_type.is_app() => return false,
                    _ => {}
                }
                if !q_lower.is_empty() {
                    let hay = format!("{} {} {}", r.value, r.group, r.note).to_lowercase();
                    if !hay.contains(&q_lower)
                        && current_override.as_ref().map(|x| x.id) != Some(r.id)
                    {
                        return false;
                    }
                }
                true
            })
            .collect();

        let filtered_count = filtered_rules.len();
        let rules_body: Vec<AnyElement> = if filtered_rules.is_empty() {
            vec![
                v_flex()
                    .py_10()
                    .px_6()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child("当前筛选条件下暂无规则"),
                    )
                    .into_any_element(),
            ]
        } else {
            filtered_rules
                .into_iter()
                .map(|r| self.render_rule_row(r, cx).into_any_element())
                .collect()
        };

        let kind_pills: Vec<_> = [
            (RuleKindFilter::All, "全部"),
            (RuleKindFilter::AppsOnly, "仅 App"),
            (RuleKindFilter::DomainsOnly, "仅域名"),
        ]
        .into_iter()
        .map(|(kf, label)| {
            let active = self.kind_filter == kf;
            div()
                .id(SharedString::from(format!("kf-{label}")))
                .px_2()
                .py_0p5()
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .when(active, |el| {
                    el.bg(bg)
                        .text_color(fg)
                        .font_weight(FontWeight::MEDIUM)
                        .shadow_sm()
                })
                .when(!active, |el| {
                    el.text_color(muted).hover(move |s| s.text_color(fg))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.kind_filter = kf;
                    cx.notify();
                }))
                .child(label)
        })
        .collect();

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
                    // Spotlight Card
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .p_4()
                            .gap_3()
                            .rounded_xl()
                            .border_1()
                            .border_color(border)
                            .bg(bg)
                            .shadow_sm()
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_2p5()
                                    .items_center()
                                    .child(div().flex_1().child(Input::new(&self.search_input)))
                                    .when(!raw_query.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .id("reset-search")
                                                .cursor_pointer()
                                                .text_xs()
                                                .text_color(primary)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.filter_group_id = None;
                                                    this.kind_filter = RuleKindFilter::All;
                                                    this.selected_bundle_id = None;
                                                    this.new_rule_type = RuleType::DomainSuffix;
                                                    this.search_input.update(cx, |input, cx| {
                                                        input.set_value("", window, cx)
                                                    });
                                                    cx.notify();
                                                }))
                                                .child("清空"),
                                        )
                                    })
                                    .child(
                                        h_flex()
                                            .p_0p5()
                                            .gap_0p5()
                                            .rounded_lg()
                                            .bg(secondary)
                                            .children(type_segments),
                                    ),
                            )
                            .when(raw_query.is_empty(), |el| {
                                el.child(
                                    h_flex()
                                        .items_center()
                                        .flex_wrap()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .child("服务包一键配:"),
                                        )
                                        .children(bundle_chips),
                                )
                            })
                            .when(raw_query.is_empty(), |el| el.children(bundle_drawer))
                            .when(!raw_query.is_empty() && clean_query.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .child("仅搜索 · 请输入有效域名或切换到进程模式"),
                                )
                            })
                            .children(lookup_card),
                    )
                    // Inline Filter Bar + Rules List Card
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .rounded_xl()
                            .border_1()
                            .border_color(border)
                            .bg(bg)
                            .overflow_hidden()
                            .child(
                                v_flex()
                                    .w_full()
                                    .px_4()
                                    .py_3()
                                    .gap_2p5()
                                    .border_b_1()
                                    .border_color(border)
                                    .bg(secondary.opacity(0.3))
                                    .child(
                                        h_flex()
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
                                                            .text_color(fg)
                                                            .child("路由规则列表"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .px_2()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .bg(secondary)
                                                            .text_color(muted)
                                                            .child(format!("{filtered_count} 条")),
                                                    ),
                                            )
                                            .child(
                                                h_flex()
                                                    .p_0p5()
                                                    .gap_0p5()
                                                    .rounded_lg()
                                                    .bg(secondary)
                                                    .children(kind_pills),
                                            ),
                                    )
                                    .child(
                                        h_flex().flex_wrap().gap_1p5().children(group_filter_pills),
                                    ),
                            )
                            .children(rules_body),
                    ),
            )
    }

    fn render_rule_row(&self, rule: &OverrideRule, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let bg = cx.theme().background;
        let fg = cx.theme().foreground;
        let secondary = cx.theme().secondary;
        let secondary_hover = cx.theme().secondary_hover;
        let list_hover = cx.theme().list_hover;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let primary_fg = cx.theme().primary_foreground;
        let primary_hover = cx.theme().primary_hover;
        let success = cx.theme().success;
        let danger = cx.theme().danger;

        let rid = rule.id;
        let is_editing = self.editing_rule_id == Some(rid);
        let current_group_label = self.workspace.group_label(&rule.group);

        let picker = if is_editing {
            let group_buttons: Vec<_> = self
                .workspace
                .groups
                .iter()
                .map(|g| {
                    let active = rule.group == g.id;
                    let gid = g.id.clone();
                    h_flex()
                        .id(SharedString::from(format!("pick-{rid}-{}", g.id)))
                        .px_2p5()
                        .py_1()
                        .rounded_lg()
                        .border_1()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .cursor_pointer()
                        .when(active, |el| {
                            el.bg(primary)
                                .border_color(primary)
                                .text_color(primary_fg)
                                .font_weight(FontWeight::MEDIUM)
                                .hover(move |s| s.bg(primary_hover))
                        })
                        .when(!active, |el| {
                            el.bg(bg)
                                .border_color(border)
                                .text_color(fg)
                                .hover(move |s| s.bg(secondary_hover).border_color(primary))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.move_rule(rid, gid.clone(), cx);
                        }))
                        .child(g.label.clone())
                })
                .collect();

            Some(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_4()
                    .py_3()
                    .flex_wrap()
                    .gap_1p5()
                    .bg(secondary.opacity(0.35))
                    .border_t_1()
                    .border_color(border)
                    .children(group_buttons),
            )
        } else {
            None
        };

        v_flex()
            .w_full()
            .flex_shrink_0()
            .border_b_1()
            .border_color(border)
            .when(!rule.enabled, |el| el.opacity(0.45))
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .hover(move |s| s.bg(list_hover.opacity(0.6)))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .id(SharedString::from(format!("toggle-{rid}")))
                                    .w(px(20.))
                                    .h(px(20.))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .hover(move |s| s.bg(secondary_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_rule(rid, cx);
                                    }))
                                    .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(
                                        if rule.enabled {
                                            success
                                        } else {
                                            muted.opacity(0.4)
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(border)
                                    .bg(secondary.opacity(0.6))
                                    .text_color(fg)
                                    .flex_shrink_0()
                                    .child(rule.rule_type.badge_label()),
                            )
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .flex_1()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(fg)
                                            .truncate()
                                            .child(rule.value.clone()),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(muted)
                                                    .truncate()
                                                    .child(rule.note.clone()),
                                            )
                                            .when(!rule.extra_flags.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .px_1p5()
                                                        .rounded_sm()
                                                        .bg(secondary.opacity(0.6))
                                                        .text_color(muted)
                                                        .child(rule.extra_flags.clone()),
                                                )
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                h_flex()
                                    .id(SharedString::from(format!("edit-grp-{rid}")))
                                    .px_2p5()
                                    .py_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if is_editing { primary } else { border })
                                    .bg(if is_editing {
                                        primary.opacity(0.12)
                                    } else {
                                        secondary.opacity(0.7)
                                    })
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if is_editing { primary } else { fg })
                                    .cursor_pointer()
                                    .hover(move |s| s.border_color(primary).bg(secondary_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.editing_rule_id = if this.editing_rule_id == Some(rid)
                                        {
                                            None
                                        } else {
                                            Some(rid)
                                        };
                                        cx.notify();
                                    }))
                                    .child(current_group_label)
                                    .child(
                                        Icon::new(if is_editing {
                                            IconName::ChevronUp
                                        } else {
                                            IconName::ChevronDown
                                        })
                                        .size(px(12.)),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("del-{rid}")))
                                    .w(px(26.))
                                    .h(px(26.))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(danger.opacity(0.12)).text_color(danger))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_rule(rid, cx);
                                    }))
                                    .child(Icon::new(IconName::Close).size(px(13.))),
                            ),
                    ),
            )
            .children(picker)
    }

    // -------------------------------------------------------------------------
    // View 2: Live Traffic (Fixed flex_shrink_0 + real scrollbar!)
    // -------------------------------------------------------------------------
    fn render_live_traffic_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = cx.theme().background;
        let fg = cx.theme().foreground;
        let border = cx.theme().border;
        let secondary = cx.theme().secondary;
        let secondary_hover = cx.theme().secondary_hover;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let primary_fg = cx.theme().primary_foreground;
        let success = cx.theme().success;

        let quick_groups: Vec<PolicyGroup> = self
            .workspace
            .groups
            .iter()
            .filter(|g| g.id != "REJECT" && g.id != "DNS Relay")
            .take(6)
            .cloned()
            .collect();

        let cards: Vec<AnyElement> = if self.live_traffic.is_empty() {
            vec![
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_10()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().text_color(fg).child("暂无最近连接记录"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child("点击右上角「刷新实时请求」从 Surge 拉取"),
                    )
                    .into_any_element(),
            ]
        } else {
            self.live_traffic
                .iter()
                .enumerate()
                .map(|(a_idx, app)| {
                    let app_override = self
                        .workspace
                        .find_active_override(&app.process, RuleType::ProcessName)
                        .cloned();

                    let app_group_pills: Vec<_> = quick_groups
                        .iter()
                        .map(|g| {
                            let is_active = app_override.as_ref().is_some_and(|r| r.group == g.id);
                            let proc_name = app.process.clone();
                            let gid = g.id.clone();
                            div()
                                .id(SharedString::from(format!("lt-app-{a_idx}-{}", g.id)))
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .border_1()
                                .text_xs()
                                .cursor_pointer()
                                .when(is_active, |el| {
                                    el.bg(primary)
                                        .border_color(primary)
                                        .text_color(primary_fg)
                                        .font_weight(FontWeight::MEDIUM)
                                })
                                .when(!is_active, |el| {
                                    el.bg(bg).border_color(border).text_color(muted).hover(
                                        move |s| {
                                            s.bg(secondary_hover)
                                                .text_color(fg)
                                                .border_color(primary)
                                        },
                                    )
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.assign_direct(
                                        proc_name.clone(),
                                        RuleType::ProcessName,
                                        gid.clone(),
                                        "实时流量一键归组".to_string(),
                                        cx,
                                    );
                                }))
                                .child(g.label.clone())
                        })
                        .collect();

                    let host_rows: Vec<_> = app
                        .hosts
                        .iter()
                        .enumerate()
                        .map(|(h_idx, (host, hits))| {
                            let host_override = self
                                .workspace
                                .find_active_override(host, RuleType::DomainSuffix)
                                .cloned();

                            let host_pills: Vec<_> = quick_groups
                                .iter()
                                .map(|g| {
                                    let active =
                                        host_override.as_ref().is_some_and(|r| r.group == g.id);
                                    let h_val = host.clone();
                                    let gid = g.id.clone();
                                    let app_n = app.process.clone();
                                    div()
                                        .id(SharedString::from(format!(
                                            "lt-h-{a_idx}-{h_idx}-{}",
                                            g.id
                                        )))
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .border_1()
                                        .text_xs()
                                        .cursor_pointer()
                                        .when(active, |el| {
                                            el.bg(primary)
                                                .border_color(primary)
                                                .text_color(primary_fg)
                                                .font_weight(FontWeight::MEDIUM)
                                        })
                                        .when(!active, |el| {
                                            el.bg(bg).border_color(border).text_color(muted).hover(
                                                move |s| {
                                                    s.bg(secondary_hover)
                                                        .text_color(fg)
                                                        .border_color(primary)
                                                },
                                            )
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.assign_direct(
                                                h_val.clone(),
                                                RuleType::DomainSuffix,
                                                gid.clone(),
                                                format!("来自 {app_n}"),
                                                cx,
                                            );
                                        }))
                                        .child(g.label.clone())
                                })
                                .collect();

                            h_flex()
                                .w_full()
                                .flex_shrink_0()
                                .px_4()
                                .py_2()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .border_t_1()
                                .border_color(border)
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .flex_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(fg)
                                                .truncate()
                                                .child(host.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .flex_shrink_0()
                                                .child(format!("{hits} 次")),
                                        )
                                        .when_some(host_override, |el, r| {
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(success.opacity(0.14))
                                                    .text_color(success)
                                                    .flex_shrink_0()
                                                    .child(format!("→ {}", r.group)),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .children(host_pills),
                                )
                        })
                        .collect();

                    v_flex()
                        .w_full()
                        .flex_shrink_0()
                        .rounded_xl()
                        .border_1()
                        .border_color(border)
                        .bg(bg)
                        .overflow_hidden()
                        .child(
                            h_flex()
                                .w_full()
                                .px_4()
                                .py_3()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .bg(secondary.opacity(0.35))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .truncate()
                                                .child(app.process.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(secondary)
                                                .text_color(muted)
                                                .flex_shrink_0()
                                                .child(format!("{} 次请求", app.total_hits)),
                                        )
                                        .when_some(app_override, |el, r| {
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(success.opacity(0.15))
                                                    .text_color(success)
                                                    .flex_shrink_0()
                                                    .child(format!("整 App → {}", r.group)),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .child(div().text_xs().text_color(muted).child("整 App:"))
                                        .children(app_group_pills),
                                ),
                        )
                        .children(host_rows)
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
                    .children(cards),
            )
    }

    // -------------------------------------------------------------------------
    // View 3: Airports & Subscriptions Management
    // -------------------------------------------------------------------------
    fn render_subscriptions_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = cx.theme().background;
        let fg = cx.theme().foreground;
        let border = cx.theme().border;
        let secondary = cx.theme().secondary;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let success = cx.theme().success;

        let airports: Vec<&ExternalResource> = self
            .external_resources
            .iter()
            .filter(|r| r.kind.contains("机场"))
            .collect();
        let rulesets: Vec<&ExternalResource> = self
            .external_resources
            .iter()
            .filter(|r| !r.kind.contains("机场"))
            .collect();

        let render_res_card = |r: &ExternalResource| {
            v_flex()
                .w_full()
                .flex_shrink_0()
                .p_4()
                .gap_2()
                .rounded_xl()
                .border_1()
                .border_color(border)
                .bg(bg)
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .truncate()
                                        .child(r.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(primary.opacity(0.12))
                                        .text_color(primary)
                                        .flex_shrink_0()
                                        .child(r.kind.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(success.opacity(0.14))
                                        .text_color(success)
                                        .flex_shrink_0()
                                        .child(r.status.clone()),
                                ),
                        )
                        .child(div().text_xs().text_color(muted).flex_shrink_0().child(
                            if r.updated_at.is_empty() {
                                r.location.clone()
                            } else {
                                format!("更新于 {}", r.updated_at)
                            },
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .px_2p5()
                        .py_1p5()
                        .rounded_md()
                        .bg(secondary.opacity(0.45))
                        .text_xs()
                        .text_color(muted)
                        .truncate()
                        .child(r.url_masked.clone()),
                )
        };

        let airport_cards: Vec<_> = airports.into_iter().map(render_res_card).collect();
        let ruleset_cards: Vec<_> = rulesets.into_iter().map(render_res_card).collect();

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
                    .gap_5()
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .gap_2p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(format!("机场订阅与节点源 ({})", airport_cards.len())),
                            )
                            .children(airport_cards),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .gap_2p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(format!(
                                        "外部规则集 RULE-SET ({})",
                                        ruleset_cards.len()
                                    )),
                            )
                            .children(ruleset_cards),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // View 4: Policy Groups & Latency Test
    // -------------------------------------------------------------------------
    fn render_groups_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = cx.theme().background;
        let fg = cx.theme().foreground;
        let border = cx.theme().border;
        let secondary = cx.theme().secondary;
        let secondary_hover = cx.theme().secondary_hover;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let success = cx.theme().success;

        let cards: Vec<_> = self
            .workspace
            .groups
            .iter()
            .enumerate()
            .map(|(idx, g)| {
                let rule_count = self
                    .workspace
                    .rules
                    .iter()
                    .filter(|r| r.enabled && r.group == g.id)
                    .count();
                let is_expanded = self.expanded_group_nodes.as_deref() == Some(g.id.as_str());
                let latency_info = self.group_latency_results.get(&g.id).cloned();
                let is_builtin = g.id == "DIRECT" || g.id == "REJECT";

                let gid_filter = g.id.clone();
                let gid_expand = g.id.clone();
                let gid_test = g.id.clone();

                let node_pills: Vec<_> = if is_expanded {
                    g.options
                        .iter()
                        .take(30)
                        .map(|opt| {
                            let is_sel = *opt == g.selected_node;
                            div()
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(if is_sel { success } else { border })
                                .bg(if is_sel { success.opacity(0.14) } else { bg })
                                .text_xs()
                                .text_color(if is_sel { success } else { fg })
                                .child(opt.clone())
                        })
                        .collect()
                } else {
                    Vec::new()
                };

                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_4()
                    .gap_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_3()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(fg)
                                                    .child(g.label.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(secondary)
                                                    .text_color(muted)
                                                    .child(g.kind.clone()),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .w(px(7.))
                                                    .h(px(7.))
                                                    .rounded_full()
                                                    .bg(success),
                                            )
                                            .child(
                                                div().text_xs().text_color(fg).child(g.subtitle()),
                                            ),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .when(!is_builtin && self.surge_cli_ready, |el| {
                                        el.child(
                                            h_flex()
                                                .id(SharedString::from(format!("grp-test-{idx}")))
                                                .px_2p5()
                                                .py_1()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(border)
                                                .bg(bg)
                                                .items_center()
                                                .gap_1()
                                                .text_xs()
                                                .text_color(fg)
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(secondary_hover).border_color(primary)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.run_group_latency_test(
                                                        gid_test.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child(Icon::new(IconName::Replace).size(px(12.)))
                                                .child("延迟测速"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("grp-view-rules-{idx}")))
                                            .px_2p5()
                                            .py_1()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(border)
                                            .bg(secondary.opacity(0.5))
                                            .text_xs()
                                            .text_color(fg)
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.bg(secondary_hover).border_color(primary)
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.filter_group_id = Some(gid_filter.clone());
                                                this.active_view = ActiveView::Routes;
                                                cx.notify();
                                            }))
                                            .child(format!("查看 {rule_count} 条规则")),
                                    )
                                    .when(!g.options.is_empty(), |el| {
                                        el.child(
                                            h_flex()
                                                .id(SharedString::from(format!("grp-nodes-{idx}")))
                                                .px_2p5()
                                                .py_1()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(border)
                                                .bg(bg)
                                                .items_center()
                                                .gap_1()
                                                .text_xs()
                                                .text_color(muted)
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(secondary_hover).text_color(fg)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.expanded_group_nodes =
                                                        if this.expanded_group_nodes.as_deref()
                                                            == Some(gid_expand.as_str())
                                                        {
                                                            None
                                                        } else {
                                                            Some(gid_expand.clone())
                                                        };
                                                    cx.notify();
                                                }))
                                                .child(format!("{} 节点", g.options.len()))
                                                .child(
                                                    Icon::new(if is_expanded {
                                                        IconName::ChevronUp
                                                    } else {
                                                        IconName::ChevronDown
                                                    })
                                                    .size(px(12.)),
                                                ),
                                        )
                                    }),
                            ),
                    )
                    .when_some(latency_info, |el, info| {
                        el.child(
                            div()
                                .w_full()
                                .px_3()
                                .py_1p5()
                                .rounded_md()
                                .bg(success.opacity(0.12))
                                .text_xs()
                                .text_color(success)
                                .child(info),
                        )
                    })
                    .when(is_expanded, |el| {
                        el.child(
                            v_flex()
                                .pt_2()
                                .gap_2()
                                .border_t_1()
                                .border_color(border)
                                .child(h_flex().flex_wrap().gap_1p5().children(node_pills)),
                        )
                    })
            })
            .collect();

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
                    .gap_3p5()
                    .children(cards),
            )
    }

    // -------------------------------------------------------------------------
    // View 5: Dedicated Route Diagnostics
    // -------------------------------------------------------------------------
    fn render_diagnostics_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = cx.theme().background;
        let fg = cx.theme().foreground;
        let border = cx.theme().border;
        let secondary = cx.theme().secondary;
        let secondary_hover = cx.theme().secondary_hover;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let primary_fg = cx.theme().primary_foreground;
        let primary_hover = cx.theme().primary_hover;
        let success = cx.theme().success;

        let quick_domains = [
            "github.com",
            "claude.ai",
            "chatgpt.com",
            "youtube.com",
            "huggingface.co",
            "baidu.com",
        ];

        let quick_chips: Vec<_> = quick_domains
            .into_iter()
            .map(|d| {
                div()
                    .id(SharedString::from(format!("diag-q-{d}")))
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .border_1()
                    .border_color(border)
                    .bg(secondary.opacity(0.45))
                    .text_xs()
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(move |s| s.bg(secondary_hover).text_color(fg).border_color(primary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.diag_input.update(cx, |inp, cx| {
                            inp.set_value(d.to_string(), window, cx);
                        });
                        this.run_diagnostics_for(d, cx);
                    }))
                    .child(d)
            })
            .collect();

        let history_cards: Vec<AnyElement> = if self.diag_history.is_empty() {
            vec![
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_10()
                    .rounded_xl()
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .items_center()
                    .gap_2()
                    .child(Icon::new(IconName::Search).size(px(22.)).text_color(muted))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child("输入任意域名或点击上方示例开始路由诊断"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child("实时调用 Surge 引擎返回：命中规则、来源、策略组和最终落地节点"),
                    )
                    .into_any_element(),
            ]
        } else {
            self.diag_history
                .iter()
                .map(|exp| {
                    v_flex()
                        .w_full()
                        .flex_shrink_0()
                        .p_4()
                        .gap_3()
                        .rounded_xl()
                        .border_1()
                        .border_color(border)
                        .bg(bg)
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(exp.query.clone()),
                                )
                                .child(
                                    div().text_xs().text_color(muted).child(format!(
                                        "{} · 耗时 {}",
                                        exp.rule_source, exp.duration
                                    )),
                                ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .p_3()
                                .rounded_lg()
                                .bg(secondary.opacity(0.4))
                                .items_center()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(bg)
                                        .border_1()
                                        .border_color(border)
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(exp.query.clone()),
                                )
                                .child(div().text_xs().text_color(muted).child("──命中──▶"))
                                .child(
                                    div()
                                        .text_xs()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(bg)
                                        .border_1()
                                        .border_color(border)
                                        .child(exp.matched_rule.clone()),
                                )
                                .when(!exp.policy_group.is_empty(), |el| {
                                    el.child(div().text_xs().text_color(muted).child("──策略组──▶"))
                                        .child(
                                            div()
                                                .text_xs()
                                                .px_2()
                                                .py_1()
                                                .rounded_md()
                                                .bg(primary.opacity(0.14))
                                                .text_color(primary)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(exp.policy_group.clone()),
                                        )
                                })
                                .when(!exp.final_node.is_empty(), |el| {
                                    el.child(
                                        div().text_xs().text_color(muted).child("──落地节点──▶"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .bg(success.opacity(0.15))
                                            .text_color(success)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(exp.final_node.clone()),
                                    )
                                }),
                        )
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
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .p_4()
                            .gap_3()
                            .rounded_xl()
                            .border_1()
                            .border_color(border)
                            .bg(bg)
                            .shadow_sm()
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_2p5()
                                    .items_center()
                                    .child(div().flex_1().child(Input::new(&self.diag_input)))
                                    .child(
                                        h_flex()
                                            .id("btn-run-diag")
                                            .px_4()
                                            .py_1p5()
                                            .rounded_lg()
                                            .bg(primary)
                                            .text_color(primary_fg)
                                            .items_center()
                                            .gap_1p5()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(primary_hover))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.run_diagnostics_from_input(cx);
                                            }))
                                            .child(
                                                Icon::new(IconName::Search)
                                                    .size(px(13.))
                                                    .text_color(primary_fg),
                                            )
                                            .child("立即诊断"),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .child(div().text_xs().text_color(muted).child("快速诊断:"))
                                    .children(quick_chips),
                            ),
                    )
                    .children(history_cards),
            )
    }

    // -------------------------------------------------------------------------
    // View 6: Change Diff Preview & Backup Center
    // -------------------------------------------------------------------------
    fn render_changes_and_backups_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = cx.theme().background;
        let fg = cx.theme().foreground;
        let border = cx.theme().border;
        let secondary = cx.theme().secondary;
        let secondary_hover = cx.theme().secondary_hover;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let success = cx.theme().success;
        let warning = cx.theme().warning;
        let danger = cx.theme().danger;

        let changes = self.workspace.compute_changes();

        let change_rows: Vec<AnyElement> = if changes.is_empty() {
            vec![
                div()
                    .p_6()
                    .text_center()
                    .text_xs()
                    .text_color(muted)
                    .child("本次会话暂无规则变更。")
                    .into_any_element(),
            ]
        } else {
            changes
                .iter()
                .map(|c| {
                    let (tag, color, desc) = match c {
                        ChangeItem::Added { value, group } => {
                            ("新增 +", success, format!("{value} → {group}"))
                        }
                        ChangeItem::Modified { value, from, to } => {
                            ("改组 ~", warning, format!("{value}: {from} → {to}"))
                        }
                        ChangeItem::Removed { value, group } => {
                            ("移除 -", danger, format!("{value} (原属 {group})"))
                        }
                        ChangeItem::Toggled { value, enabled } => (
                            if *enabled { "启用" } else { "暂停" },
                            primary,
                            value.clone(),
                        ),
                    };
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .px_4()
                        .py_2p5()
                        .items_center()
                        .gap_3()
                        .border_t_1()
                        .border_color(border)
                        .child(
                            div()
                                .text_xs()
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .bg(color.opacity(0.14))
                                .text_color(color)
                                .font_weight(FontWeight::MEDIUM)
                                .child(tag),
                        )
                        .child(div().text_xs().text_color(fg).child(desc))
                        .into_any_element()
                })
                .collect()
        };

        let backup_rows: Vec<_> = self
            .backups
            .iter()
            .map(|b| {
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_4()
                    .py_3()
                    .justify_between()
                    .items_center()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(fg)
                                    .child(b.name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(b.path.display().to_string()),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(secondary)
                            .text_color(muted)
                            .child(format!("{} 个文件", b.file_count)),
                    )
            })
            .collect();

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
                    .gap_5()
                    // Change Diff Card
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .rounded_xl()
                            .border_1()
                            .border_color(border)
                            .bg(bg)
                            .overflow_hidden()
                            .child(
                                h_flex()
                                    .px_4()
                                    .py_3()
                                    .justify_between()
                                    .items_center()
                                    .bg(secondary.opacity(0.3))
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(fg)
                                                    .child("与启动时对比"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(secondary)
                                                    .text_color(muted)
                                                    .child(format!("{} 处变更", changes.len())),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id("toggle-src-code")
                                                    .px_2p5()
                                                    .py_1()
                                                    .rounded_md()
                                                    .border_1()
                                                    .border_color(border)
                                                    .bg(bg)
                                                    .text_xs()
                                                    .text_color(fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(secondary_hover))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.show_source_code =
                                                            !this.show_source_code;
                                                        cx.notify();
                                                    }))
                                                    .child(if self.show_source_code {
                                                        "收起规则预览"
                                                    } else {
                                                        "展开规则预览"
                                                    }),
                                            )
                                            .child(
                                                h_flex()
                                                    .id("copy-rules-btn")
                                                    .px_2p5()
                                                    .py_1()
                                                    .rounded_md()
                                                    .border_1()
                                                    .border_color(border)
                                                    .bg(bg)
                                                    .items_center()
                                                    .gap_1()
                                                    .text_xs()
                                                    .text_color(fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(secondary_hover))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.copy_rules(cx);
                                                    }))
                                                    .child(Icon::new(IconName::Copy).size(px(12.)))
                                                    .child("复制完整 [Rule]（含私有链接）"),
                                            ),
                                    ),
                            )
                            .children(change_rows)
                            .when(self.show_source_code, |el| {
                                el.child(
                                    div()
                                        .w_full()
                                        .p_4()
                                        .border_t_1()
                                        .border_color(border)
                                        .bg(secondary.opacity(0.4))
                                        .text_xs()
                                        .text_color(fg)
                                        .child(self.workspace.render_rules(true)),
                                )
                            }),
                    )
                    // Backup Snapshots Card
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .rounded_xl()
                            .border_1()
                            .border_color(border)
                            .bg(bg)
                            .overflow_hidden()
                            .child(
                                h_flex()
                                    .px_4()
                                    .py_3()
                                    .justify_between()
                                    .items_center()
                                    .bg(secondary.opacity(0.3))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(fg)
                                            .child(format!(
                                                "配置快照备份 ({} 份)",
                                                self.backups.len()
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child("备份包含完整 Surge Profiles 目录，随时可还原"),
                                    ),
                            )
                            .children(backup_rows),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // View 7: Final Config (expanded includes + merged local module rules)
    // -------------------------------------------------------------------------
    fn render_final_config_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = cx.theme().background;
        let fg = cx.theme().foreground;
        let border = cx.theme().border;
        let secondary = cx.theme().secondary;
        let secondary_hover = cx.theme().secondary_hover;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let primary_fg = cx.theme().primary_foreground;
        let primary_hover = cx.theme().primary_hover;
        let warning = cx.theme().warning;
        let mono = cx.theme().mono_font_family.clone();

        let config = self.workspace.render_final_config(!self.show_private_links);
        let line_count = config.lines().count();
        let section_count = config
            .lines()
            .filter(|l| l.starts_with('[') && l.ends_with(']'))
            .count();

        let header = h_flex()
            .px_4()
            .py_3()
            .justify_between()
            .items_center()
            .gap_3()
            .bg(secondary.opacity(0.3))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child("完整生效配置"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(secondary)
                            .text_color(muted)
                            .child(format!("{line_count} 行")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(secondary)
                            .text_color(muted)
                            .child(format!("{section_count} 个段")),
                    )
                    .when(self.workspace.is_draft_mode, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(warning.opacity(0.14))
                                .text_color(warning)
                                .child("草稿状态 · 含未应用修改"),
                        )
                    })
                    .when(self.show_private_links, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(warning.opacity(0.14))
                                .text_color(warning)
                                .child("含私有链接与节点凭据，请勿分享"),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .id("toggle-private-links")
                            .px_2p5()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .bg(bg)
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(fg)
                            .cursor_pointer()
                            .hover(move |s| s.bg(secondary_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_private_links = !this.show_private_links;
                                cx.notify();
                            }))
                            .child(
                                Icon::new(if self.show_private_links {
                                    IconName::EyeOff
                                } else {
                                    IconName::Eye
                                })
                                .size(px(12.)),
                            )
                            .child(if self.show_private_links {
                                "隐藏私有链接与凭据"
                            } else {
                                "显示私有链接与凭据"
                            }),
                    )
                    .child(
                        h_flex()
                            .id("copy-final-config")
                            .px_2p5()
                            .py_1()
                            .rounded_md()
                            .bg(primary)
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(primary_fg)
                            .cursor_pointer()
                            .hover(move |s| s.bg(primary_hover))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_final_config(cx)))
                            .child(
                                Icon::new(IconName::Copy)
                                    .size(px(12.))
                                    .text_color(primary_fg),
                            )
                            .child("复制完整配置"),
                    ),
            );

        let body: AnyElement = if config.is_empty() {
            div()
                .w_full()
                .p_6()
                .rounded_xl()
                .border_1()
                .border_color(border)
                .bg(bg)
                .text_center()
                .text_sm()
                .text_color(muted)
                .child(
                    self.workspace
                        .error
                        .clone()
                        .unwrap_or_else(|| "当前没有可展示的最终配置".to_string()),
                )
                .into_any_element()
        } else {
            let rows: Vec<AnyElement> = config
                .lines()
                .enumerate()
                .map(|(idx, line)| {
                    let is_section = line.starts_with('[') && line.ends_with(']');
                    let is_comment = line.trim_start().starts_with('#');
                    let color = if is_section {
                        primary
                    } else if is_comment {
                        muted
                    } else {
                        fg
                    };
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .w(px(30.))
                                .flex_shrink_0()
                                .text_right()
                                .text_color(muted.opacity(0.55))
                                .child(format!("{}", idx + 1)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .text_color(color)
                                .when(is_section, |el| el.font_weight(FontWeight::SEMIBOLD))
                                .child(line.to_string()),
                        )
                        .into_any_element()
                })
                .collect();

            v_flex()
                .w_full()
                .rounded_xl()
                .border_1()
                .border_color(border)
                .bg(bg)
                .overflow_hidden()
                .child(header)
                .child(
                    v_flex()
                        .w_full()
                        .p_4()
                        .gap_0p5()
                        .bg(secondary.opacity(0.35))
                        .border_t_1()
                        .border_color(border)
                        .font_family(mono)
                        .text_xs()
                        .line_height(relative(1.65))
                        .children(rows),
                )
                .into_any_element()
        };

        div()
            .id("final-config-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(v_flex().w_full().flex_shrink_0().p_6().child(body))
    }

    // -------------------------------------------------------------------------
    // Bottom Status Bar
    // -------------------------------------------------------------------------
    fn render_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let secondary = cx.theme().secondary;
        let muted = cx.theme().muted_foreground;
        let success = cx.theme().success;
        let danger = cx.theme().danger;

        h_flex()
            .w_full()
            .flex_shrink_0()
            .px_6()
            .py_2()
            .justify_between()
            .items_center()
            .border_t_1()
            .border_color(border)
            .bg(secondary.opacity(0.25))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(7.))
                            .h(px(7.))
                            .rounded_full()
                            .bg(if self.status_is_error {
                                danger
                            } else {
                                success
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if self.status_is_error { danger } else { muted })
                            .child(self.status_message.clone()),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(if self.workspace.error.is_some() {
                        "只读"
                    } else if self.workspace.is_draft_mode {
                        "仅草稿"
                    } else {
                        "正式 · 自动备份"
                    }),
            )
    }
}

impl Render for SurgePilotApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = cx.theme().background;
        let fg = cx.theme().foreground;

        let body: AnyElement = match self.active_view {
            ActiveView::Dns => self.render_dns(cx).into_any_element(),
            ActiveView::Routes => self.render_routes_view(cx).into_any_element(),
            ActiveView::LiveTraffic => self.render_live_traffic_view(cx).into_any_element(),
            ActiveView::Subscriptions => self.render_subscriptions_view(cx).into_any_element(),
            ActiveView::Groups => self.render_groups_view(cx).into_any_element(),
            ActiveView::Diagnostics => self.render_diagnostics_view(cx).into_any_element(),
            ActiveView::ChangesAndBackups => {
                self.render_changes_and_backups_view(cx).into_any_element()
            }
            ActiveView::FinalConfig => self.render_final_config_view(cx).into_any_element(),
        };

        h_flex()
            .size_full()
            .bg(bg)
            .text_color(fg)
            .child(self.render_sidebar(cx))
            .child(
                v_flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.render_toolbar(cx))
                    .child(body)
                    .child(self.render_footer(cx)),
            )
    }
}
