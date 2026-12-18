mod dns;
mod routes;
pub mod style;
mod views;

use crate::apps::{InstalledApp, discover_installed_apps};
use crate::surge::{
    AppTrafficGroup, BackupEntry, ChangeItem, ExternalResource, OverrideRule, PolicyGroup,
    RouteExplain, RuleType, SERVICE_BUNDLES, SurgeWorkspace, create_surge_backup,
    explain_domain_via_cli, fetch_external_resources, fetch_live_traffic, has_surge_cli,
    list_backups, normalize_input, rule_has_flag, set_rule_flag, test_policy_group_latency,
    update_all_external_resources,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use style::{
    Palette, animated_toast, animated_view, breathing_dot, color_dot, spinning_icon,
    sync_component_theme,
};

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon_128.png");

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActiveView {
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
pub(super) enum RuleKindFilter {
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
    view_transition_seq: u64,
    // Search & live diagnostics
    search_input: Entity<InputState>,
    diag_input: Entity<InputState>,
    new_rule_type: RuleType,
    diag_seq: u64,
    diag_loading_query: Option<String>,
    // Dedicated 3-step Rule Composer
    composer_open: bool,
    composer_seq: u64,
    composer_type: RuleType,
    composer_group: String,
    composer_flags: String,
    composer_error: Option<String>,
    composer_value_input: Entity<InputState>,
    composer_note_input: Entity<InputState>,
    // Filtering & inline editing
    filter_group_id: Option<String>,
    kind_filter: RuleKindFilter,
    editing_rule_id: Option<u64>,
    rule_edit_id: Option<u64>,
    picker_seq: u64,
    editor_seq: u64,
    edit_type: RuleType,
    edit_group: String,
    edit_flags: String,
    edit_error: Option<String>,
    edit_value_input: Entity<InputState>,
    edit_note_input: Entity<InputState>,
    highlighted_rule_value: Option<String>,
    highlight_seq: u64,
    // Apps & bundles & async states
    installed_apps: Vec<InstalledApp>,
    apps_loaded: bool,
    apps_scanning: bool,
    selected_bundle_id: Option<&'static str>,
    bundle_seq: u64,
    expanded_group_nodes: Option<String>,
    group_expand_seq: u64,
    testing_group_id: Option<String>,
    traffic_loading: bool,
    ext_loading: bool,
    group_latency_results: HashMap<String, String>,
    live_traffic: Vec<AppTrafficGroup>,
    external_resources: Vec<ExternalResource>,
    backups: Vec<BackupEntry>,
    diag_history: Vec<RouteExplain>,
    show_source_code: bool,
    show_private_links: bool,
    // Status bar + floating animated toast
    status_message: SharedString,
    status_is_error: bool,
    toast_visible: bool,
    toast_seq: u64,
    is_dark: bool,
    surge_cli_ready: bool,
    app_icon: Arc<Image>,
    _subscriptions: Vec<Subscription>,
}

impl SurgePilotApp {
    pub fn new(workspace: SurgeWorkspace, window: &mut Window, cx: &mut Context<Self>) -> Self {
        sync_component_theme(false, Some(window), cx);

        let surge_cli_ready = has_surge_cli();
        let live_traffic = if surge_cli_ready {
            fetch_live_traffic()
        } else {
            Vec::new()
        };
        let external_resources = fetch_external_resources(&workspace.active_profile_name);
        let backups = list_backups();

        let default_group = workspace
            .groups
            .iter()
            .find(|g| g.id != "DIRECT" && g.id != "REJECT" && g.id != "DNS Relay")
            .or_else(|| workspace.groups.first())
            .map(|g| g.id.clone())
            .unwrap_or_else(|| "Proxy".to_string());

        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(
                "搜索已有规则，或输入域名查 Surge 真实命中（如 baidu.com、github.com）",
            )
        });
        let diag_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入要诊断的域名或完整网址，如 baidu.com、github.com、claude.ai...")
        });
        let composer_value_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入域名、网址或关键词，如 baidu.com、api.openai.com")
        });
        let composer_note_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("备注（可选，例如：国内直连、AI 工具）")
        });
        let edit_value_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("匹配值：域名、关键词、进程名或 App 路径")
        });
        let edit_note_input = cx.new(|cx| InputState::new(window, cx).placeholder("备注（可选）"));

        let sub1 = cx.subscribe_in(&search_input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.editing_rule_id = None;
                this.rule_edit_id = None;
                let text = this.search_input.read(cx).value();
                let t = text.trim();
                if !t.is_empty() {
                    let looks_like_path = t.starts_with('/') || t.ends_with(".app/");
                    if looks_like_path
                        || (!t.contains('.') && t.chars().next().is_some_and(|c| c.is_uppercase()))
                    {
                        this.new_rule_type = RuleType::ProcessName;
                    } else if t.contains('.')
                        && !t.chars().any(char::is_whitespace)
                        && this.new_rule_type == RuleType::ProcessName
                        && !this.installed_apps.iter().any(|app| {
                            app.executable.eq_ignore_ascii_case(t)
                                || app.bundle_path.eq_ignore_ascii_case(t)
                        })
                    {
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
                if this.new_rule_type == RuleType::ProcessName {
                    this.ensure_apps_scanned(cx);
                    this.diag_loading_query = None;
                } else {
                    let q = t.to_string();
                    this.schedule_live_explain(&q, cx);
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

        let sub3 = cx.subscribe_in(
            &composer_value_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.composer_error = None;
                    let text = this.composer_value_input.read(cx).value();
                    let t = text.trim();
                    if t.starts_with('/') || t.ends_with(".app/") {
                        this.set_composer_type(RuleType::ProcessName, cx);
                    }
                    cx.notify();
                }
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.submit_composer(window, cx);
                }
            },
        );

        let sub4 = cx.subscribe_in(
            &composer_note_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.submit_composer(window, cx);
                }
            },
        );

        let (dns, dns_sub) = dns::Panel::new(window, cx);
        let blocked = workspace.error.is_some();
        let status_message = workspace.error.clone().unwrap_or_else(|| {
            if !workspace.is_draft_mode {
                return format!(
                    "正式模式 · {} 条个人规则 · 修改前自动备份并校验",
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
            view_transition_seq: 1,
            search_input,
            diag_input,
            new_rule_type: RuleType::DomainSuffix,
            diag_seq: 0,
            diag_loading_query: None,
            composer_open: false,
            composer_seq: 0,
            composer_type: RuleType::DomainSuffix,
            composer_group: default_group,
            composer_flags: "extended-matching".to_string(),
            composer_error: None,
            composer_value_input,
            composer_note_input,
            filter_group_id: None,
            kind_filter: RuleKindFilter::All,
            editing_rule_id: None,
            rule_edit_id: None,
            picker_seq: 0,
            editor_seq: 0,
            edit_type: RuleType::DomainSuffix,
            edit_group: String::new(),
            edit_flags: String::new(),
            edit_error: None,
            edit_value_input,
            edit_note_input,
            highlighted_rule_value: None,
            highlight_seq: 0,
            installed_apps: Vec::new(),
            apps_loaded: false,
            apps_scanning: false,
            selected_bundle_id: None,
            bundle_seq: 0,
            expanded_group_nodes: None,
            group_expand_seq: 0,
            testing_group_id: None,
            traffic_loading: false,
            ext_loading: false,
            group_latency_results: HashMap::new(),
            live_traffic,
            external_resources,
            backups,
            diag_history: Vec::new(),
            show_source_code: false,
            show_private_links: false,
            status_message: status_message.into(),
            status_is_error: blocked,
            toast_visible: false,
            toast_seq: 0,
            is_dark: false,
            surge_cli_ready,
            app_icon: Arc::new(Image::from_bytes(ImageFormat::Png, APP_ICON_PNG.to_vec())),
            _subscriptions: vec![sub1, sub2, sub3, sub4, dns_sub],
        }
    }

    pub(super) fn switch_view(&mut self, view: ActiveView, cx: &mut Context<Self>) {
        if self.active_view != view {
            self.active_view = view;
            self.view_transition_seq = self.view_transition_seq.wrapping_add(1);
            if view == ActiveView::LiveTraffic && self.live_traffic.is_empty() {
                self.refresh_live_traffic(cx);
            }
            cx.notify();
        }
    }

    pub(super) fn set_status(
        &mut self,
        msg: impl Into<SharedString>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        self.status_message = msg.into();
        self.status_is_error = is_error;
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast_visible = true;
        cx.notify();

        let wait_ms = if is_error { 5600 } else { 3800 };
        let timer = cx
            .background_executor()
            .timer(Duration::from_millis(wait_ms));
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |app, cx| {
                if app.toast_seq == seq {
                    app.toast_visible = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn flash_highlight(&mut self, value: String, cx: &mut Context<Self>) {
        self.highlight_seq = self.highlight_seq.wrapping_add(1);
        let seq = self.highlight_seq;
        self.highlighted_rule_value = Some(value);
        let timer = cx.background_executor().timer(Duration::from_millis(3200));
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |app, cx| {
                if app.highlight_seq == seq {
                    app.highlighted_rule_value = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // -------------------------------------------------------------------------
    // Dedicated 3-Step Rule Composer Actions
    // -------------------------------------------------------------------------
    pub(super) fn open_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_open = true;
        self.composer_seq = self.composer_seq.wrapping_add(1);
        self.composer_error = None;
        self.selected_bundle_id = None;
        if self.composer_type == RuleType::ProcessName {
            self.ensure_apps_scanned(cx);
        }
        let handle = self.composer_value_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    pub(super) fn open_composer_with(
        &mut self,
        value: String,
        rt: RuleType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composer_open = true;
        self.composer_seq = self.composer_seq.wrapping_add(1);
        self.composer_error = None;
        self.selected_bundle_id = None;
        self.set_composer_type(rt, cx);
        self.composer_value_input
            .update(cx, |inp, cx| inp.set_value(value, window, cx));
        let handle = self.composer_value_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    pub(super) fn set_composer_type(&mut self, rt: RuleType, cx: &mut Context<Self>) {
        if self.composer_type != rt {
            self.composer_type = rt;
            self.composer_flags = match rt {
                RuleType::DomainSuffix | RuleType::DomainKeyword => "extended-matching".to_string(),
                RuleType::Domain | RuleType::ProcessName => String::new(),
            };
        }
        if rt == RuleType::ProcessName {
            self.ensure_apps_scanned(cx);
        }
        self.composer_error = None;
        cx.notify();
    }

    pub(super) fn submit_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw_val = self.composer_value_input.read(cx).value().to_string();
        let note = self.composer_note_input.read(cx).value().to_string();
        let mut flags = self.composer_flags.clone();
        if self.composer_type.is_app() {
            flags = set_rule_flag(&flags, "extended-matching", false);
        } else {
            flags = set_rule_flag(&flags, "include-children", false);
        }
        match self.workspace.upsert_rule_with_options(
            &raw_val,
            self.composer_type,
            &self.composer_group,
            &flags,
            &note,
        ) {
            Ok(clean) => {
                self.composer_open = false;
                self.composer_error = None;
                self.filter_group_id = None;
                self.kind_filter = RuleKindFilter::All;
                self.composer_value_input
                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                self.composer_note_input
                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                self.flash_highlight(clean.clone(), cx);
                let label = self.workspace.group_label(&self.composer_group);
                self.persist_change(format!("已新增规则 {clean} →「{label}」"), cx);
            }
            Err(e) => {
                self.composer_error = Some(e);
                cx.notify();
            }
        }
    }

    // -------------------------------------------------------------------------
    // Debounced Async Live Surge Explanation (for baidu.com / ChinaMax.list)
    // -------------------------------------------------------------------------
    pub(super) fn schedule_live_explain(&mut self, raw: &str, cx: &mut Context<Self>) {
        self.diag_seq = self.diag_seq.wrapping_add(1);
        let seq = self.diag_seq;
        if !self.surge_cli_ready || self.new_rule_type.is_app() {
            self.diag_loading_query = None;
            return;
        }
        let clean = normalize_input(raw, RuleType::DomainSuffix);
        if clean.is_empty() || !clean.contains('.') {
            self.diag_loading_query = None;
            return;
        }
        if self
            .diag_history
            .iter()
            .any(|r| r.query.eq_ignore_ascii_case(&clean))
        {
            self.diag_loading_query = None;
            return;
        }
        self.diag_loading_query = Some(clean.clone());
        let timer = cx.background_executor().timer(Duration::from_millis(320));
        cx.spawn(async move |this, cx| {
            timer.await;
            let should_run = this
                .update(cx, |app, _| app.diag_seq == seq)
                .unwrap_or(false);
            if !should_run {
                return;
            }
            let q_bg = clean.clone();
            let res = cx
                .background_executor()
                .spawn(async move { explain_domain_via_cli(&q_bg) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.diag_seq != seq {
                    return;
                }
                app.diag_loading_query = None;
                if let Ok(info) = res {
                    app.diag_history
                        .retain(|d| !d.query.eq_ignore_ascii_case(&info.query));
                    app.diag_history.insert(0, info);
                    app.diag_history.truncate(16);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn persist_change(&mut self, action: String, cx: &mut Context<Self>) {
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
        self.status_message = "正在备份、应用并核对 Surge 规则…".into();
        self.status_is_error = false;
        cx.notify();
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

    pub(super) fn refresh_live_traffic(&mut self, cx: &mut Context<Self>) {
        if self.traffic_loading {
            return;
        }
        self.traffic_loading = true;
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { fetch_live_traffic() });
        cx.spawn(async move |this, cx| {
            let traffic = task.await;
            let _ = this.update(cx, |app, cx| {
                app.traffic_loading = false;
                app.live_traffic = traffic;
                app.set_status(
                    format!(
                        "已拉取最近活跃的 {} 个 App 连接记录",
                        app.live_traffic.len()
                    ),
                    false,
                    cx,
                );
            });
        })
        .detach();
    }

    pub(super) fn refresh_external_resources(&mut self, cx: &mut Context<Self>) {
        if self.ext_loading {
            return;
        }
        self.ext_loading = true;
        let profile = self.workspace.active_profile_name.clone();
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let res = update_all_external_resources();
            let list = fetch_external_resources(&profile);
            (res, list)
        });
        cx.spawn(async move |this, cx| {
            let (res, list) = task.await;
            let _ = this.update(cx, |app, cx| {
                app.ext_loading = false;
                match res {
                    Ok(msg) => {
                        app.external_resources = list;
                        app.set_status(msg, false, cx);
                    }
                    Err(e) => {
                        app.set_status(format!("更新订阅/规则集失败: {e}"), true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn run_group_latency_test(&mut self, group_id: String, cx: &mut Context<Self>) {
        if self.testing_group_id.is_some() {
            return;
        }
        self.testing_group_id = Some(group_id.clone());
        cx.notify();
        let gid = group_id.clone();
        let task = cx
            .background_executor()
            .spawn(async move { test_policy_group_latency(&gid) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.testing_group_id = None;
                match res {
                    Ok(info) => {
                        app.group_latency_results
                            .insert(group_id.clone(), info.clone());
                        app.set_status(format!("策略组「{group_id}」测速完成：{info}"), false, cx);
                    }
                    Err(e) => {
                        app.group_latency_results
                            .insert(group_id.clone(), format!("测速失败: {e}"));
                        app.set_status(format!("策略组「{group_id}」测速失败: {e}"), true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn run_diagnostics_for(&mut self, domain: &str, cx: &mut Context<Self>) {
        let clean = normalize_input(domain, RuleType::DomainSuffix);
        if clean.is_empty() {
            return;
        }
        self.diag_seq = self.diag_seq.wrapping_add(1);
        let seq = self.diag_seq;
        self.diag_loading_query = Some(clean.clone());
        cx.notify();
        let q = clean.clone();
        let task = cx
            .background_executor()
            .spawn(async move { explain_domain_via_cli(&q) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.diag_seq == seq {
                    app.diag_loading_query = None;
                }
                match res {
                    Ok(info) => {
                        let summary = if !info.ruleset_name.is_empty() {
                            format!(
                                "诊断完成：{clean} 命中 {} → {}",
                                info.ruleset_name, info.final_node
                            )
                        } else {
                            format!("诊断完成：{clean} → {}", info.final_node)
                        };
                        app.diag_history
                            .retain(|d| !d.query.eq_ignore_ascii_case(&info.query));
                        app.diag_history.insert(0, info);
                        app.diag_history.truncate(16);
                        app.set_status(summary, false, cx);
                    }
                    Err(e) => {
                        app.set_status(format!("诊断失败: {e}"), true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn run_diagnostics_from_input(&mut self, cx: &mut Context<Self>) {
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
        sync_component_theme(self.is_dark, Some(window), cx);
        cx.notify();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        if self.active_view == ActiveView::Dns {
            self.host_undo(cx);
            return;
        }
        self.editing_rule_id = None;
        self.rule_edit_id = None;
        if self.workspace.undo() {
            self.persist_change("已撤销上一步改动".to_string(), cx);
        }
    }

    pub(super) fn copy_rules(&mut self, cx: &mut Context<Self>) {
        if self.workspace.error.is_some() {
            return;
        }
        let content = self.workspace.render_rules(false);
        cx.write_to_clipboard(ClipboardItem::new_string(content));
        self.set_status("已复制完整 [Rule]，含私有规则源，请勿分享", false, cx);
    }

    pub(super) fn copy_final_config(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn assign_query_to_group(&mut self, group_id: String, cx: &mut Context<Self>) {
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
        self.flash_highlight(clean.clone(), cx);
        let label = self.workspace.group_label(&group_id);
        self.persist_change(format!("已将 {clean} 归入「{label}」"), cx);
    }

    pub(super) fn assign_direct(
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

    pub(super) fn apply_bundle(
        &mut self,
        bundle_id: &'static str,
        group_id: String,
        cx: &mut Context<Self>,
    ) {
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

    pub(super) fn move_rule(&mut self, rule_id: u64, group_id: String, cx: &mut Context<Self>) {
        if let Some(val) = self.workspace.move_rule(rule_id, &group_id) {
            self.editing_rule_id = None;
            self.flash_highlight(val.clone(), cx);
            let label = self.workspace.group_label(&group_id);
            self.persist_change(format!("已将 {val} 切换至「{label}」"), cx);
        }
    }

    pub(super) fn toggle_rule(&mut self, rule_id: u64, cx: &mut Context<Self>) {
        if let Some((val, enabled)) = self.workspace.toggle_rule(rule_id) {
            let state = if enabled { "启用" } else { "暂停" };
            self.persist_change(format!("规则 {val} 已{state}"), cx);
        }
    }

    pub(super) fn delete_rule(&mut self, rule_id: u64, cx: &mut Context<Self>) {
        if let Some(val) = self.workspace.delete_rule(rule_id) {
            if self.editing_rule_id == Some(rule_id) {
                self.editing_rule_id = None;
            }
            if self.rule_edit_id == Some(rule_id) {
                self.rule_edit_id = None;
            }
            self.persist_change(format!("已移除 {val}"), cx);
        }
    }

    pub(super) fn ensure_apps_scanned(&mut self, cx: &mut Context<Self>) {
        if self.apps_loaded || self.apps_scanning {
            return;
        }
        self.apps_scanning = true;
        let task = cx
            .background_executor()
            .spawn(async move { discover_installed_apps() });
        cx.spawn(async move |this, cx| {
            let apps = task.await;
            let _ = this.update(cx, |app, cx| {
                app.installed_apps = apps;
                app.apps_loaded = true;
                app.apps_scanning = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn rescan_apps(&mut self, cx: &mut Context<Self>) {
        if self.apps_scanning {
            return;
        }
        self.apps_scanning = true;
        self.apps_loaded = false;
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { discover_installed_apps() });
        cx.spawn(async move |this, cx| {
            let apps = task.await;
            let _ = this.update(cx, |app, cx| {
                app.installed_apps = apps;
                app.apps_loaded = true;
                app.apps_scanning = false;
                app.set_status(
                    format!("已扫描到 {} 个本机 App", app.installed_apps.len()),
                    false,
                    cx,
                );
            });
        })
        .detach();
    }

    pub(super) fn open_rule_editor(
        &mut self,
        rule: &OverrideRule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rule_edit_id = Some(rule.id);
        self.editing_rule_id = None;
        self.editor_seq = self.editor_seq.wrapping_add(1);
        self.edit_type = rule.rule_type;
        self.edit_group = rule.group.clone();
        self.edit_flags = rule.extra_flags.clone();
        self.edit_error = None;
        self.edit_value_input.update(cx, |input, cx| {
            input.set_value(rule.value.clone(), window, cx)
        });
        self.edit_note_input.update(cx, |input, cx| {
            input.set_value(rule.note.clone(), window, cx)
        });
        cx.notify();
    }

    pub(super) fn save_rule_edit(&mut self, cx: &mut Context<Self>) {
        let Some(rule_id) = self.rule_edit_id else {
            return;
        };
        let value = self.edit_value_input.read(cx).value().to_string();
        let note = self.edit_note_input.read(cx).value().to_string();
        let mut flags = self.edit_flags.clone();
        if self.edit_type.is_app() {
            flags = set_rule_flag(&flags, "extended-matching", false);
        } else {
            flags = set_rule_flag(&flags, "include-children", false);
        }
        match self.workspace.update_rule(
            rule_id,
            self.edit_type,
            &value,
            &self.edit_group,
            &flags,
            &note,
        ) {
            Ok(clean) => {
                self.rule_edit_id = None;
                self.edit_error = None;
                self.flash_highlight(clean.clone(), cx);
                self.persist_change(format!("已更新规则 {clean}"), cx);
            }
            Err(e) => {
                self.edit_error = Some(e);
                cx.notify();
            }
        }
    }

    pub(super) fn toggle_rule_flag(&mut self, rule_id: u64, flag: &str, cx: &mut Context<Self>) {
        let Some(rule) = self.workspace.rules.iter().find(|r| r.id == rule_id) else {
            return;
        };
        let enabled = !rule_has_flag(&rule.extra_flags, flag);
        match self.workspace.update_rule_flag(rule_id, flag, enabled) {
            Ok(Some(value)) => {
                if self.rule_edit_id == Some(rule_id) {
                    self.edit_flags = set_rule_flag(&self.edit_flags, flag, enabled);
                }
                self.persist_change(
                    format!(
                        "已{} {value} 的 {flag}",
                        if enabled { "开启" } else { "关闭" }
                    ),
                    cx,
                );
            }
            Ok(None) => {}
            Err(e) => self.set_status(e, true, cx),
        }
    }

    // -------------------------------------------------------------------------
    // Refined Grouped Sidebar with Breathing Live Indicator
    // -------------------------------------------------------------------------
    fn render_sidebar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let active_rule_count = self.workspace.rules.iter().filter(|r| r.enabled).count();
        let changes_count = self.workspace.compute_changes().len();

        let nav_groups: [(&str, &[(ActiveView, &str, IconName, Option<String>)]); 3] = [
            (
                "分流管理",
                &[
                    (
                        ActiveView::Routes,
                        "我的路由",
                        IconName::Network,
                        Some(active_rule_count.to_string()),
                    ),
                    (
                        ActiveView::LiveTraffic,
                        "实时流量",
                        IconName::Globe,
                        Some(self.live_traffic.len().to_string()),
                    ),
                    (
                        ActiveView::Groups,
                        "策略组与测速",
                        IconName::LayoutDashboard,
                        Some(self.workspace.groups.len().to_string()),
                    ),
                ],
            ),
            (
                "网络与诊断",
                &[
                    (
                        ActiveView::Diagnostics,
                        "路由诊断",
                        IconName::Inspector,
                        None,
                    ),
                    (ActiveView::Dns, "DNS 与 Host", IconName::HardDrive, None),
                    (
                        ActiveView::Subscriptions,
                        "机场与订阅",
                        IconName::RefreshCw,
                        Some(self.external_resources.len().to_string()),
                    ),
                ],
            ),
            (
                "版本与配置",
                &[
                    (
                        ActiveView::ChangesAndBackups,
                        "变更与备份",
                        IconName::GalleryVerticalEnd,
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
                ],
            ),
        ];

        let nav_sections: Vec<AnyElement> = nav_groups
            .into_iter()
            .map(|(section_title, items)| {
                let rows: Vec<_> = items
                    .iter()
                    .map(|(view, title, icon_name, badge)| {
                        let view = *view;
                        let is_active = self.active_view == view;
                        h_flex()
                            .id(SharedString::from(format!("nav-{title}")))
                            .w_full()
                            .px_2p5()
                            .py_2()
                            .rounded_xl()
                            .items_center()
                            .justify_between()
                            .relative()
                            .cursor_pointer()
                            .when(is_active, |el| {
                                el.bg(p.surface)
                                    .border_1()
                                    .border_color(p.border)
                                    .shadow(p.subtle_shadows())
                                    .text_color(p.fg)
                                    .font_weight(FontWeight::SEMIBOLD)
                            })
                            .when(!is_active, |el| {
                                el.border_1()
                                    .border_color(hsla(0., 0., 0., 0.))
                                    .text_color(p.fg_secondary)
                                    .hover(move |s| {
                                        s.bg(p.surface.opacity(if p.is_dark { 0.45 } else { 0.65 }))
                                            .text_color(p.fg)
                                    })
                                    .active(move |s| s.bg(p.surface_active))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.switch_view(view, cx);
                            }))
                            .when(is_active, |el| {
                                el.child(
                                    div()
                                        .w(px(3.))
                                        .h(px(16.))
                                        .rounded_full()
                                        .bg(p.accent)
                                        .absolute()
                                        .left(px(4.))
                                        .with_animation(
                                            SharedString::from(format!(
                                                "nav-pill-{}",
                                                self.view_transition_seq
                                            )),
                                            Animation::new(Duration::from_millis(200))
                                                .with_easing(ease_out_quint()),
                                            |pill, d| pill.opacity(d).h(px(6. + 10. * d)),
                                        ),
                                )
                            })
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2p5()
                                    .pl_1()
                                    .child(
                                        Icon::new(icon_name.clone()).size(px(15.)).text_color(
                                            if is_active { p.accent } else { p.fg_muted },
                                        ),
                                    )
                                    .child(div().text_sm().child(*title)),
                            )
                            .when_some(badge.clone(), |el, b| {
                                let is_change = b.starts_with('+');
                                el.child(
                                    div()
                                        .text_xs()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .font_weight(if is_active || is_change {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .bg(if is_change {
                                            p.warning.opacity(0.16)
                                        } else if is_active {
                                            p.accent_soft
                                        } else {
                                            p.canvas.opacity(0.85)
                                        })
                                        .text_color(if is_change {
                                            p.warning
                                        } else if is_active {
                                            p.accent
                                        } else {
                                            p.fg_muted
                                        })
                                        .child(b),
                                )
                            })
                    })
                    .collect();

                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .px_3()
                            .pb_0p5()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg_muted)
                            .child(section_title),
                    )
                    .children(rows)
                    .into_any_element()
            })
            .collect();

        let (mode_label, mode_color) = if self.workspace.error.is_some() {
            ("只读 · 请检查配置", p.danger)
        } else if self.workspace.is_draft_mode {
            ("仅草稿 · 未切线上", p.warning)
        } else if self.busy {
            ("正在应用规则…", p.accent)
        } else if self.workspace.detached() {
            ("独立规则 · 修改即生效", p.success)
        } else {
            ("正式模式 · 修改即生效", p.success)
        };

        v_flex()
            .w(px(236.))
            .h_full()
            .flex_shrink_0()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.border)
            .justify_between()
            .child(
                v_flex()
                    .p_3()
                    .gap_4()
                    // Brand & Live Profile Card
                    .child(
                        v_flex()
                            .p_2p5()
                            .gap_2p5()
                            .rounded_xl()
                            .bg(p.surface.opacity(if p.is_dark { 0.55 } else { 0.85 }))
                            .border_1()
                            .border_color(p.border)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .p_0p5()
                                            .rounded_xl()
                                            .bg(p.surface)
                                            .shadow(p.subtle_shadows())
                                            .flex_shrink_0()
                                            .child(
                                                img(self.app_icon.clone())
                                                    .w(px(34.))
                                                    .h(px(34.))
                                                    .rounded_lg(),
                                            ),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_0p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(p.fg)
                                                    .child("Surge Pilot"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(p.fg_muted)
                                                    .truncate()
                                                    .child(
                                                        self.workspace.active_profile_name.clone(),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .px_2()
                                    .py_1()
                                    .rounded_lg()
                                    .bg(mode_color.opacity(0.12))
                                    .items_center()
                                    .gap_1p5()
                                    .when(self.busy, |el| {
                                        el.child(spinning_icon("sb-busy-spin", px(11.), mode_color))
                                    })
                                    .when(!self.busy, |el| {
                                        el.child(breathing_dot("sb-mode-dot", px(6.), mode_color))
                                    })
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(mode_color)
                                            .truncate()
                                            .child(mode_label),
                                    ),
                            ),
                    )
                    // Grouped Navigation
                    .child(v_flex().gap_3p5().children(nav_sections)),
            )
            // Sidebar Footer
            .child(
                h_flex()
                    .p_3()
                    .justify_between()
                    .items_center()
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(if self.surge_cli_ready {
                                breathing_dot("sb-cli-dot", px(5.), p.success).into_any_element()
                            } else {
                                color_dot(p.fg_muted.opacity(0.5), px(6.)).into_any_element()
                            })
                            .child(div().text_xs().text_color(p.fg_muted).child(
                                if self.surge_cli_ready {
                                    "surge-cli 已连接"
                                } else {
                                    "离线模式"
                                },
                            )),
                    )
                    .child(
                        h_flex()
                            .id("sb-toggle-theme")
                            .px_2p5()
                            .py_1()
                            .rounded_lg()
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface)
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_secondary)
                            .hover(move |s| {
                                s.bg(p.surface_hover)
                                    .text_color(p.fg)
                                    .border_color(p.accent.opacity(0.5))
                            })
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_theme(window, cx)),
                            )
                            .child(
                                Icon::new(if self.is_dark {
                                    IconName::Sun
                                } else {
                                    IconName::Moon
                                })
                                .size(px(13.))
                                .text_color(if self.is_dark { p.warning } else { p.accent }),
                            )
                            .child(if self.is_dark { "浅色" } else { "深色" }),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // Top Toolbar with Prominent "+ 新增规则" Primary CTA
    // -------------------------------------------------------------------------
    fn render_toolbar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let undo_len = if self.active_view == ActiveView::Dns {
            self.dns.history.len()
        } else {
            self.workspace.history.len()
        };

        let (icon_name, title, subtitle) = match self.active_view {
            ActiveView::Routes => (
                IconName::Network,
                "我的路由",
                format!(
                    "{} 条个人专属规则 · 支持搜线上规则集命中与三步新建规则",
                    self.workspace.rules.len()
                ),
            ),
            ActiveView::Dns => (
                IconName::HardDrive,
                "DNS 与 Host",
                "本地记录独立保存 · 远程映射由 Surge 同步".to_string(),
            ),
            ActiveView::LiveTraffic => (
                IconName::Globe,
                "实时流量（按 App 聚合）",
                "查看此刻联网的 App 与域名，零打字一键归入策略组".to_string(),
            ),
            ActiveView::Subscriptions => (
                IconName::RefreshCw,
                "机场与订阅管理",
                format!(
                    "管理「{}」引用的机场节点订阅与外部规则集",
                    self.workspace.active_profile_name
                ),
            ),
            ActiveView::Groups => (
                IconName::LayoutDashboard,
                "策略组与延迟测试",
                "查看每个策略组当前选中节点，并支持调用 Surge 实时测速".to_string(),
            ),
            ActiveView::Diagnostics => (
                IconName::Inspector,
                "路由诊断",
                "输入任意域名或网址，查看 Surge 真实命中的规则、规则集、子规则与落地节点"
                    .to_string(),
            ),
            ActiveView::ChangesAndBackups => (
                IconName::GalleryVerticalEnd,
                "变更与备份",
                "查看会话 Diff 影响范围，随时创建或查阅配置快照备份".to_string(),
            ),
            ActiveView::FinalConfig => (
                IconName::FileText,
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
            .bg(p.surface)
            .border_b_1()
            .border_color(p.border)
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(34.))
                            .h(px(34.))
                            .rounded_xl()
                            .bg(p.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(Icon::new(icon_name).size(px(17.)).text_color(p.accent)),
                    )
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.fg)
                                    .child(title),
                            )
                            .child(div().text_xs().text_color(p.fg_muted).child(subtitle)),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .when(self.active_view == ActiveView::Routes, |el| {
                        let open = self.composer_open;
                        el.child(
                            h_flex()
                                .id("tb-new-rule")
                                .px_3p5()
                                .py_1p5()
                                .rounded_xl()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .when(!open, |el| {
                                    el.bg(p.primary_gradient())
                                        .text_color(p.accent_fg)
                                        .shadow(p.accent_shadows())
                                        .hover(move |s| s.bg(p.primary_gradient_hover()))
                                })
                                .when(open, |el| {
                                    el.bg(p.accent_soft)
                                        .border_1()
                                        .border_color(p.accent.opacity(0.45))
                                        .text_color(p.accent)
                                        .hover(move |s| s.bg(p.accent.opacity(0.18)))
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.composer_open {
                                        this.composer_open = false;
                                        this.composer_error = None;
                                        cx.notify();
                                    } else {
                                        this.open_composer(window, cx);
                                    }
                                }))
                                .child(
                                    Icon::new(if open {
                                        IconName::ChevronUp
                                    } else {
                                        IconName::Plus
                                    })
                                    .size(px(13.))
                                    .text_color(if open {
                                        p.accent
                                    } else {
                                        p.accent_fg
                                    }),
                                )
                                .child(if open {
                                    "收起新增面板"
                                } else {
                                    "新增规则"
                                }),
                        )
                    })
                    .when(self.active_view == ActiveView::LiveTraffic, |el| {
                        el.child(
                            h_flex()
                                .id("tb-refresh-traffic")
                                .px_3()
                                .py_1p5()
                                .rounded_xl()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(p.surface)
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.fg)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_live_traffic(cx);
                                }))
                                .when(self.traffic_loading, |el| {
                                    el.child(spinning_icon("tb-lt-spin", px(13.), p.accent))
                                })
                                .when(!self.traffic_loading, |el| {
                                    el.child(
                                        Icon::new(IconName::RefreshCw)
                                            .size(px(13.))
                                            .text_color(p.accent),
                                    )
                                })
                                .child(if self.traffic_loading {
                                    "拉取中…"
                                } else {
                                    "刷新实时请求"
                                }),
                        )
                    })
                    .when(self.active_view == ActiveView::Subscriptions, |el| {
                        el.child(
                            h_flex()
                                .id("tb-update-ext")
                                .px_3p5()
                                .py_1p5()
                                .rounded_xl()
                                .bg(p.primary_gradient())
                                .text_color(p.accent_fg)
                                .shadow(p.accent_shadows())
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.primary_gradient_hover()))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_external_resources(cx);
                                }))
                                .when(self.ext_loading, |el| {
                                    el.child(spinning_icon("tb-ext-spin", px(13.), p.accent_fg))
                                })
                                .when(!self.ext_loading, |el| {
                                    el.child(
                                        Icon::new(IconName::RefreshCw)
                                            .size(px(13.))
                                            .text_color(p.accent_fg),
                                    )
                                })
                                .child(if self.ext_loading {
                                    "更新中…"
                                } else {
                                    "更新全部外部资源"
                                }),
                        )
                    })
                    .when(self.active_view == ActiveView::ChangesAndBackups, |el| {
                        el.child(
                            h_flex()
                                .id("tb-new-backup")
                                .px_3p5()
                                .py_1p5()
                                .rounded_xl()
                                .bg(p.primary_gradient())
                                .text_color(p.accent_fg)
                                .shadow(p.accent_shadows())
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.primary_gradient_hover()))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.create_backup_now(cx);
                                }))
                                .child(
                                    Icon::new(IconName::Check)
                                        .size(px(13.))
                                        .text_color(p.accent_fg),
                                )
                                .child("立即创建备份"),
                        )
                    })
                    .child(
                        h_flex()
                            .id("tb-undo")
                            .px_3()
                            .py_1p5()
                            .rounded_xl()
                            .border_1()
                            .border_color(p.border_strong)
                            .bg(p.surface_subtle)
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .when(undo_len > 0, |el| {
                                el.cursor_pointer()
                                    .text_color(p.fg)
                                    .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| this.undo(cx)))
                            })
                            .when(undo_len == 0, |el| el.opacity(0.42).text_color(p.fg_muted))
                            .child(Icon::new(IconName::Undo2).size(px(13.)))
                            .child(if undo_len > 0 {
                                format!("撤销 ({undo_len})")
                            } else {
                                "撤销".to_string()
                            }),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // Floating Animated Toast Notification
    // -------------------------------------------------------------------------
    fn render_toast(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.toast_visible {
            return None;
        }
        let col = if self.status_is_error {
            p.danger
        } else {
            p.success
        };
        let icon = if self.status_is_error {
            IconName::CircleAlert
        } else {
            IconName::CircleCheck
        };
        Some(
            div()
                .absolute()
                .bottom(px(44.))
                .right(px(24.))
                .max_w(px(460.))
                .child(animated_toast(
                    SharedString::from(format!("toast-{}", self.toast_seq)),
                    h_flex()
                        .id("toast-pill")
                        .px_3p5()
                        .py_2p5()
                        .rounded_xl()
                        .bg(p.surface)
                        .border_1()
                        .border_color(col.opacity(0.35))
                        .shadow(p.floating_shadows())
                        .items_center()
                        .gap_2p5()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toast_visible = false;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .w(px(24.))
                                .h(px(24.))
                                .rounded_full()
                                .bg(col.opacity(0.14))
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(Icon::new(icon).size(px(14.)).text_color(col)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.fg)
                                .child(self.status_message.clone()),
                        )
                        .child(
                            Icon::new(IconName::Close)
                                .size(px(12.))
                                .text_color(p.fg_muted),
                        ),
                ))
                .into_any_element(),
        )
    }

    // -------------------------------------------------------------------------
    // Sleek Bottom Status Bar
    // -------------------------------------------------------------------------
    fn render_footer(&self, p: Palette) -> impl IntoElement {
        let dot_col = if self.status_is_error {
            p.danger
        } else if self.busy {
            p.accent
        } else {
            p.success
        };

        h_flex()
            .w_full()
            .flex_shrink_0()
            .px_6()
            .py_2()
            .justify_between()
            .items_center()
            .border_t_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .when(self.busy, |el| {
                        el.child(spinning_icon("ft-busy-spin", px(12.), p.accent))
                    })
                    .when(!self.busy, |el| el.child(color_dot(dot_col, px(7.))))
                    .child(
                        div()
                            .text_xs()
                            .text_color(if self.status_is_error {
                                p.danger
                            } else {
                                p.fg_muted
                            })
                            .child(self.status_message.clone()),
                    ),
            )
            .child(div().text_xs().text_color(p.fg_muted).child(
                if self.workspace.error.is_some() {
                    "只读模式"
                } else if self.workspace.is_draft_mode {
                    "仅草稿"
                } else {
                    "正式模式 · 自动备份校验"
                },
            ))
    }
}

impl Render for SurgePilotApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);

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

        let animated_body = animated_view(
            SharedString::from(format!("view-anim-{}", self.view_transition_seq)),
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .child(body),
        );

        let toast = self.render_toast(p, cx);

        h_flex()
            .size_full()
            .bg(p.canvas)
            .text_color(p.fg)
            .relative()
            .child(self.render_sidebar(p, cx))
            .child(
                v_flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .overflow_hidden()
                    .bg(p.canvas)
                    .child(self.render_toolbar(p, cx))
                    .child(animated_body)
                    .child(self.render_footer(p)),
            )
            .children(toast)
    }
}
