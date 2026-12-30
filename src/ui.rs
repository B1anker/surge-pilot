mod app_update;
mod backups;
mod dns;
mod export;
mod group_source;
mod mihomo_core;
mod routes;
pub mod style;
mod subscriptions;
mod views;
mod chrome;
mod sidebar;
mod toolbar;

use crate::apps::{InstalledApp, app_icon_lookup_keys, discover_installed_apps};
use crate::surge::{
    AppTrafficGroup, BackupEntry, ChangeItem, DnsLatencyReport, ExternalResource,
    HourlyTrafficReport, OverrideRule, PolicyGroup, ProcessTrafficBreakdown, RecentTrafficSnapshot,
    RouteExplain, RuleType, RuleUsageStat, SERVICE_BUNDLES, SurgeWorkspace, TrafficStatDb,
    TrafficSummary, TrafficWindow, build_rule_hits_index, display_process_name,
    format_bytes, format_rate, normalize_input, rule_has_flag, rule_process_value, set_rule_flag,
};
use gpui_kit::TestSupportExt;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use style::{Palette, animated_view, sync_component_theme};

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon_128.png");
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

actions!(
    surge_pilot,
    [
        Quit,
        CloseWindow,
        FocusSearch,
        NewRule,
        PublishChanges,
        UndoAction,
        ToggleInspector,
        ToggleTheme,
        DismissOverlay,
        SwitchView1,
        SwitchView2,
        SwitchView3,
        SwitchView4,
        SwitchView5,
        SwitchView6,
        SwitchView7,
        SwitchView8,
        CheckUpdates,
    ]
);

pub fn bind_keys(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| {
                window.remove_window();
            });
        }
    });
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    #[cfg(target_os = "macos")]
    cx.set_menus(vec![
        Menu::new("Surge Pilot").items([
            MenuItem::action("检查更新与安装…", CheckUpdates),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("退出 Surge Pilot", Quit),
        ]),
        Menu::new("窗口").items([MenuItem::action("关闭窗口", CloseWindow)]),
    ]);
    #[cfg(not(target_os = "macos"))]
    cx.set_menus(vec![
        Menu::new("Surge Pilot").items([
            MenuItem::action("检查更新与安装…", CheckUpdates),
            MenuItem::action("退出 Surge Pilot", Quit),
        ]),
        Menu::new("窗口").items([MenuItem::action("关闭窗口", CloseWindow)]),
    ]);

    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-k", FocusSearch, Some("SurgePilot")),
        KeyBinding::new("cmd-f", FocusSearch, Some("SurgePilot")),
        KeyBinding::new("cmd-n", NewRule, Some("SurgePilot")),
        KeyBinding::new("cmd-s", PublishChanges, Some("SurgePilot")),
        KeyBinding::new("cmd-z", UndoAction, Some("SurgePilot")),
        KeyBinding::new("cmd-i", ToggleInspector, Some("SurgePilot")),
        KeyBinding::new("cmd-shift-l", ToggleTheme, Some("SurgePilot")),
        KeyBinding::new("escape", DismissOverlay, Some("SurgePilot")),
        KeyBinding::new("cmd-1", SwitchView1, Some("SurgePilot")),
        KeyBinding::new("cmd-2", SwitchView2, Some("SurgePilot")),
        KeyBinding::new("cmd-3", SwitchView3, Some("SurgePilot")),
        KeyBinding::new("cmd-4", SwitchView4, Some("SurgePilot")),
        KeyBinding::new("cmd-5", SwitchView5, Some("SurgePilot")),
        KeyBinding::new("cmd-6", SwitchView6, Some("SurgePilot")),
        KeyBinding::new("cmd-7", SwitchView7, Some("SurgePilot")),
        KeyBinding::new("cmd-8", SwitchView8, Some("SurgePilot")),
    ]);
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("alt-f4", Quit, None),
        KeyBinding::new("ctrl-w", CloseWindow, None),
        KeyBinding::new("ctrl-k", FocusSearch, Some("SurgePilot")),
        KeyBinding::new("ctrl-f", FocusSearch, Some("SurgePilot")),
        KeyBinding::new("ctrl-n", NewRule, Some("SurgePilot")),
        KeyBinding::new("ctrl-s", PublishChanges, Some("SurgePilot")),
        KeyBinding::new("ctrl-z", UndoAction, Some("SurgePilot")),
        KeyBinding::new("ctrl-i", ToggleInspector, Some("SurgePilot")),
        KeyBinding::new("ctrl-shift-l", ToggleTheme, Some("SurgePilot")),
        KeyBinding::new("escape", DismissOverlay, Some("SurgePilot")),
        KeyBinding::new("ctrl-1", SwitchView1, Some("SurgePilot")),
        KeyBinding::new("ctrl-2", SwitchView2, Some("SurgePilot")),
        KeyBinding::new("ctrl-3", SwitchView3, Some("SurgePilot")),
        KeyBinding::new("ctrl-4", SwitchView4, Some("SurgePilot")),
        KeyBinding::new("ctrl-5", SwitchView5, Some("SurgePilot")),
        KeyBinding::new("ctrl-6", SwitchView6, Some("SurgePilot")),
        KeyBinding::new("ctrl-7", SwitchView7, Some("SurgePilot")),
        KeyBinding::new("ctrl-8", SwitchView8, Some("SurgePilot")),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActiveView {
    Routes,
    LiveTraffic,
    Dns,
    Groups,
    Diagnostics,
    Subscriptions,
    ChangesAndBackups,
    FinalConfig,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RuleKindFilter {
    All,
    DomainSuffix,
    Domain,
    DomainKeyword,
    ProcessName,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InspectorMode {
    EditRule(u64),
    CreateRule,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ZoomDragKind {
    LeftHandle,
    RightHandle,
    MoveWindow,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ZoomDragState {
    pub kind: ZoomDragKind,
    pub origin_x: Pixels,
    pub origin_start: f32,
    pub origin_end: f32,
}

pub struct SurgePilotApp {
    focus_handle: FocusHandle,
    dns: dns::Panel,
    subs: subscriptions::Panel,
    backups_panel: backups::Panel,
    export_panel: export::Panel,
    import_panel: export::ImportPanel,
    mihomo_core_panel: mihomo_core::MihomoCorePanel,
    app_update_modal: Entity<app_update::AppUpdateModal>,
    workspace: SurgeWorkspace,
    saved: SurgeWorkspace,
    busy: bool,
    active_view: ActiveView,
    view_transition_seq: u64,
    // Unified search & live diagnostics
    search_input: Entity<InputState>,
    diag_input: Entity<InputState>,
    new_rule_type: RuleType,
    diag_seq: u64,
    diag_loading_query: Option<String>,
    // Collapsible Right Inspector (Edit Rule or Create Rule)
    inspector_open: bool,
    inspector_mounted: bool,
    inspector_slide_from_edge: bool,
    inspector_unmount_seq: u64,
    inspector_mode: Option<InspectorMode>,
    inspector_seq: u64,
    inspector_app_picker_open: bool,
    // Precomputed O(1) render caches (avoid per-frame allocations during animations)
    cached_pending_changes: Vec<ChangeItem>,
    cached_dirty_ids: HashSet<u64>,
    cached_rule_hits: HashMap<u64, u64>,
    cached_total_personal_hits: u64,
    cached_max_personal_hits: u64,
    cached_rule_icons: HashMap<u64, Arc<Image>>,
    // Create Rule form state
    composer_type: RuleType,
    composer_group: String,
    composer_flags: String,
    composer_error: Option<String>,
    composer_value_input: Entity<InputState>,
    composer_note_input: Entity<InputState>,
    // Edit Rule form state
    edit_type: RuleType,
    edit_group: String,
    edit_flags: String,
    edit_error: Option<String>,
    edit_value_input: Entity<InputState>,
    edit_note_input: Entity<InputState>,
    // Filtering & inline quick policy picker
    filter_group_id: Option<String>,
    kind_filter: RuleKindFilter,
    only_enabled_filter: bool,
    editing_rule_id: Option<u64>,
    picker_seq: u64,
    highlighted_rule_value: Option<String>,
    highlight_seq: u64,
    // Service bundles on-demand bar
    bundles_open: bool,
    selected_bundle_id: Option<&'static str>,
    bundle_seq: u64,
    // Apps & async views state
    installed_apps: Vec<InstalledApp>,
    app_icons: HashMap<String, Arc<Image>>,
    apps_loaded: bool,
    apps_scanning: bool,
    expanded_group_nodes: Option<String>,
    group_expand_seq: u64,
    group_source_modal: Option<String>,
    group_source_applying: bool,
    testing_group_id: Option<String>,
    traffic_loading: bool,
    zoom_start: f32,
    zoom_end: f32,
    zoom_drag: Option<ZoomDragState>,
    zoom_bounds: Rc<Cell<Bounds<Pixels>>>,
    traffic_preset_override: Option<TrafficWindow>,
    expanded_traffic_apps: HashMap<String, u64>,
    traffic_expand_seq: u64,
    live_auto_refresh: bool,
    live_poll_seq: u64,
    live_recent_window: String,
    live_recent_req_count: usize,
    traffic_summary: Option<TrafficSummary>,
    traffic_stat_db: TrafficStatDb,
    process_breakdown: ProcessTrafficBreakdown,
    hourly_traffic: Option<HourlyTrafficReport>,
    dns_latency: Option<DnsLatencyReport>,
    rule_usage: Vec<RuleUsageStat>,
    telemetry_seq: u64,
    ext_loading: bool,
    group_latency_results: HashMap<String, String>,
    live_traffic: Vec<AppTrafficGroup>,
    external_resources: Vec<ExternalResource>,
    backups: Vec<BackupEntry>,
    diag_history: Vec<RouteExplain>,
    show_source_code: bool,
    show_private_links: bool,
    // Floating draft bar & top-right toast
    floating_bar_seq: u64,
    had_pending_changes: bool,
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
    pub(super) fn services(cx: &App) -> crate::core::AppServices {
        cx.try_global::<crate::core::AppServices>()
            .cloned()
            .unwrap_or_else(crate::core::AppServices::live)
    }

    pub fn new(workspace: SurgeWorkspace, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let services = Self::services(cx);
        services.telemetry.ensure_recorder();
        sync_component_theme(false, Some(window), cx);
        let focus_handle = cx.focus_handle();
        let app_update_modal = cx.new(app_update::AppUpdateModal::new);
        let sub_update = cx.subscribe(
            &app_update_modal,
            |app: &mut SurgePilotApp, _, ev: &app_update::AppUpdateEvent, cx| match ev {
                app_update::AppUpdateEvent::Status { message, is_error } => {
                    app.set_status(message.clone(), *is_error, cx);
                }
                app_update::AppUpdateEvent::StateChanged => {
                    cx.notify();
                }
            },
        );

        let surge_cli_ready = services.routing.is_ready();
        let (
            recent_snapshot,
            traffic_summary,
            traffic_stat_db,
            process_breakdown,
            hourly_traffic,
            rule_usage,
        ) = if surge_cli_ready {
            services.telemetry.fetch_dashboard(true)
        } else {
            (
                RecentTrafficSnapshot::default(),
                None,
                TrafficStatDb::default(),
                ProcessTrafficBreakdown::default(),
                None,
                Vec::new(),
            )
        };
        let live_recent_window = recent_snapshot.time_span_label();
        let live_recent_req_count = recent_snapshot.request_count;
        let live_traffic = recent_snapshot.groups;
        let dns_latency = if surge_cli_ready {
            services.telemetry.fetch_dns_latency()
        } else {
            None
        };
        let external_resources = services
            .resources
            .fetch_resources(&workspace.active_profile_name, &workspace.groups);
        let backups = services.backups.list_backups();

        let default_group = workspace
            .groups
            .iter()
            .find(|g| g.id != "DIRECT" && g.id != "REJECT" && g.id != "DNS Relay")
            .or_else(|| workspace.groups.first())
            .map(|g| g.id.clone())
            .unwrap_or_else(|| "Proxy".to_string());

        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索规则、App，或输入域名查 Surge 命中…")
        });
        let diag_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入要诊断的域名或完整网址，如 baidu.com、github.com、claude.ai…")
        });
        let composer_value_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("例如 api.openai.com、github.com"));
        let composer_note_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("备注（可选，例如：AI 工具）"));
        let edit_value_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("匹配值：域名、关键词、进程名或 App 路径")
        });
        let edit_note_input = cx.new(|cx| InputState::new(window, cx).placeholder("备注（可选）"));

        let initial_rule = workspace.rules.first().cloned();
        let (inspector_open, inspector_mode, edit_type, edit_group, edit_flags) =
            if let Some(r) = &initial_rule {
                edit_value_input.update(cx, |inp, cx| inp.set_value(r.value.clone(), window, cx));
                edit_note_input.update(cx, |inp, cx| inp.set_value(r.note.clone(), window, cx));
                (
                    false,
                    Some(InspectorMode::EditRule(r.id)),
                    r.rule_type,
                    r.group.clone(),
                    r.extra_flags.clone(),
                )
            } else {
                (
                    false,
                    None,
                    RuleType::DomainSuffix,
                    default_group.clone(),
                    String::new(),
                )
            };

        let sub1 = cx.subscribe_in(&search_input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.editing_rule_id = None;
                let text = this.search_input.read(cx).value();
                let t = text.trim();
                if !t.is_empty() {
                    let looks_like_path = t.starts_with('/')
                        || t.ends_with(".app/")
                        || t.contains('\\')
                        || t.to_ascii_lowercase().ends_with(".exe");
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
                    if t.starts_with('/')
                        || t.ends_with(".app/")
                        || t.contains('\\')
                        || t.to_ascii_lowercase().ends_with(".exe")
                    {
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

        let sub5 = cx.subscribe_in(
            &edit_value_input,
            window,
            |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.edit_error = None;
                    cx.notify();
                }
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.save_rule_edit(cx);
                }
            },
        );

        let sub6 = cx.subscribe_in(
            &edit_note_input,
            window,
            |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.edit_error = None;
                    cx.notify();
                }
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.save_rule_edit(cx);
                }
            },
        );

        let (dns, dns_sub) = dns::Panel::new(window, cx);
        let (subs, subs_sub) = subscriptions::Panel::new(&external_resources, window, cx);
        let (backups_panel, backups_sub) =
            backups::Panel::new(&backups, &workspace.active_profile_name, window, cx);
        let blocked = workspace.error.is_some();
        let status_message = workspace.error.clone().unwrap_or_else(|| {
            if !workspace.is_draft_mode {
                return format!(
                    "已就绪 · {} 条个人规则 · 改动先暂存，按 ⌘S 统一发布",
                    workspace.rules.len()
                );
            }
            format!(
                "草稿模式 · {} 条规则 · 备份 {} 份 · 未修改 Surge 线上流量",
                workspace.rules.len(),
                backups.len()
            )
        });

        let mut app = Self {
            focus_handle,
            dns,
            subs,
            backups_panel,
            export_panel: export::Panel::new(),
            import_panel: export::ImportPanel::new(),
            mihomo_core_panel: mihomo_core::MihomoCorePanel::new(window, cx),
            app_update_modal,
            saved: workspace.clone(),
            busy: false,
            workspace,
            active_view: if std::env::args().any(|s| s == "--hosts") {
                ActiveView::Dns
            } else if std::env::args().any(|s| s == "--subscriptions") {
                ActiveView::Subscriptions
            } else if std::env::args().any(|s| s == "--backups") {
                ActiveView::ChangesAndBackups
            } else {
                ActiveView::Routes
            },
            view_transition_seq: 1,
            search_input,
            diag_input,
            new_rule_type: RuleType::DomainSuffix,
            diag_seq: 0,
            diag_loading_query: None,
            inspector_open,
            inspector_mounted: inspector_open,
            inspector_slide_from_edge: false,
            inspector_unmount_seq: 0,
            inspector_mode,
            inspector_seq: 1,
            inspector_app_picker_open: false,
            cached_pending_changes: Vec::new(),
            cached_dirty_ids: HashSet::new(),
            cached_rule_hits: HashMap::new(),
            cached_total_personal_hits: 0,
            cached_max_personal_hits: 1,
            cached_rule_icons: HashMap::new(),
            composer_type: RuleType::DomainSuffix,
            composer_group: default_group,
            composer_flags: "extended-matching".to_string(),
            composer_error: None,
            composer_value_input,
            composer_note_input,
            edit_type,
            edit_group,
            edit_flags,
            edit_error: None,
            edit_value_input,
            edit_note_input,
            filter_group_id: None,
            kind_filter: RuleKindFilter::All,
            only_enabled_filter: false,
            editing_rule_id: None,
            picker_seq: 0,
            highlighted_rule_value: None,
            highlight_seq: 0,
            bundles_open: false,
            selected_bundle_id: None,
            bundle_seq: 0,
            installed_apps: Vec::new(),
            app_icons: HashMap::new(),
            apps_loaded: false,
            apps_scanning: false,
            expanded_group_nodes: None,
            group_expand_seq: 0,
            group_source_modal: None,
            group_source_applying: false,
            testing_group_id: None,
            traffic_loading: false,
            zoom_start: 0.0,
            zoom_end: 1.0,
            zoom_drag: None,
            zoom_bounds: Rc::new(Cell::new(Bounds::default())),
            traffic_preset_override: None,
            expanded_traffic_apps: HashMap::new(),
            traffic_expand_seq: 1,
            live_auto_refresh: true,
            live_poll_seq: 0,
            live_recent_window,
            live_recent_req_count,
            traffic_summary,
            traffic_stat_db,
            process_breakdown,
            hourly_traffic,
            dns_latency,
            rule_usage,
            telemetry_seq: 1,
            ext_loading: false,
            group_latency_results: HashMap::new(),
            live_traffic,
            external_resources,
            backups,
            diag_history: Vec::new(),
            show_source_code: false,
            show_private_links: false,
            floating_bar_seq: 0,
            had_pending_changes: false,
            status_message: status_message.into(),
            status_is_error: blocked,
            toast_visible: false,
            toast_seq: 0,
            is_dark: false,
            surge_cli_ready,
            app_icon: Arc::new(Image::from_bytes(ImageFormat::Png, APP_ICON_PNG.to_vec())),
            _subscriptions: vec![
                sub1,
                sub2,
                sub3,
                sub4,
                sub5,
                sub6,
                dns_sub,
                subs_sub,
                backups_sub,
                sub_update,
            ],
        };
        app.rebuild_render_caches();
        app.ensure_apps_scanned(cx);
        app.startup_update_checks(cx);
        if app.active_view == ActiveView::Dns {
            app.ensure_dns_initial_diagnosis(cx);
        }
        app
    }

    pub(super) fn rebuild_render_caches(&mut self) {
        self.cached_pending_changes = self.workspace.compute_changes_against(&self.saved.rules);

        let saved_map: HashMap<(RuleType, String), &OverrideRule> = self
            .saved
            .rules
            .iter()
            .map(|r| ((r.rule_type, r.value.to_lowercase()), r))
            .collect();
        let mut dirty_ids = HashSet::new();
        for r in &self.workspace.rules {
            let key = (r.rule_type, r.value.to_lowercase());
            let is_dirty = match saved_map.get(&key) {
                None => true,
                Some(old) => {
                    old.group != r.group
                        || old.enabled != r.enabled
                        || old.extra_flags != r.extra_flags
                        || old.note != r.note
                }
            };
            if is_dirty {
                dirty_ids.insert(r.id);
            }
        }
        self.cached_dirty_ids = dirty_ids;

        let hits_idx = build_rule_hits_index(&self.rule_usage);
        let mut rule_hits = HashMap::new();
        let mut total_hits = 0u64;
        let mut max_hits = 1u64;
        for r in &self.workspace.rules {
            let key = (
                r.rule_type,
                r.value.trim().trim_end_matches('/').to_lowercase(),
            );
            if let Some(&hits) = hits_idx.get(&key) {
                if hits > 0 {
                    rule_hits.insert(r.id, hits);
                    total_hits += hits;
                    if hits > max_hits {
                        max_hits = hits;
                    }
                }
            }
        }
        self.cached_rule_hits = rule_hits;
        self.cached_total_personal_hits = total_hits;
        self.cached_max_personal_hits = max_hits;

        let mut rule_icons = HashMap::new();
        if !self.app_icons.is_empty() {
            for r in &self.workspace.rules {
                if r.rule_type.is_app() {
                    if let Some(icon) = self.resolve_app_icon(&r.value) {
                        rule_icons.insert(r.id, icon);
                    }
                }
            }
        }
        self.cached_rule_icons = rule_icons;
    }

    pub(super) fn pending_changes(&self) -> &[ChangeItem] {
        &self.cached_pending_changes
    }

    pub(super) fn set_inspector_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if open {
            if !self.inspector_mounted {
                self.inspector_slide_from_edge = true;
                self.inspector_mounted = true;
            }
            self.inspector_open = true;
            self.inspector_unmount_seq = self.inspector_unmount_seq.wrapping_add(1);
            cx.notify();
        } else {
            self.inspector_open = false;
            self.inspector_unmount_seq = self.inspector_unmount_seq.wrapping_add(1);
            let seq = self.inspector_unmount_seq;
            cx.notify();
            let timer = cx.background_executor().timer(Duration::from_millis(320));
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |app, cx| {
                    if !app.inspector_open && app.inspector_unmount_seq == seq {
                        app.inspector_mounted = false;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub(super) fn switch_view(&mut self, view: ActiveView, cx: &mut Context<Self>) {
        if self.active_view != view {
            self.subs.replacement = None;
            self.subs.deferred_replacement = None;
            self.active_view = view;
            self.view_transition_seq = self.view_transition_seq.wrapping_add(1);
            // Stop any prior LiveTraffic polling loop immediately on view change
            self.live_poll_seq = self.live_poll_seq.wrapping_add(1);
            if view == ActiveView::LiveTraffic {
                self.refresh_live_traffic_with_mode(true, cx);
                if self.live_auto_refresh {
                    self.start_live_traffic_poller(cx);
                }
            } else if view == ActiveView::Dns {
                if self.dns_latency.is_none() {
                    self.refresh_dns_latency(cx);
                }
                self.ensure_dns_initial_diagnosis(cx);
            }
            cx.notify();
        }
    }

    pub(super) fn apply_traffic_preset(&mut self, w: TrafficWindow, cx: &mut Context<Self>) {
        let n = self
            .hourly_traffic
            .as_ref()
            .map(|h| h.hours.len())
            .unwrap_or(0);
        let denom = n.saturating_sub(1).max(1) as f32;
        match w {
            TrafficWindow::Today => {
                self.zoom_start = 0.0;
                self.zoom_end = 1.0;
                self.traffic_preset_override = None;
            }
            TrafficWindow::ThisMonth => {
                self.zoom_start = 0.0;
                self.zoom_end = 1.0;
                self.traffic_preset_override = Some(TrafficWindow::ThisMonth);
            }
            TrafficWindow::H12 => {
                self.zoom_end = 1.0;
                self.zoom_start = if n > 12 { (n - 12) as f32 / denom } else { 0.0 };
                self.traffic_preset_override = Some(TrafficWindow::H12);
            }
            TrafficWindow::H6 => {
                self.zoom_end = 1.0;
                self.zoom_start = if n > 6 { (n - 6) as f32 / denom } else { 0.0 };
                self.traffic_preset_override = Some(TrafficWindow::H6);
            }
            TrafficWindow::M60 => {
                self.zoom_end = 1.0;
                self.zoom_start = if n > 2 { (n - 2) as f32 / denom } else { 0.0 };
                self.traffic_preset_override = Some(TrafficWindow::M60);
            }
            TrafficWindow::M5 | TrafficWindow::M15 | TrafficWindow::H24 => {
                self.zoom_end = 1.0;
                self.zoom_start = if matches!(w, TrafficWindow::H24) {
                    0.0
                } else if n > 2 {
                    (n - 2) as f32 / denom
                } else {
                    0.0
                };
                self.traffic_preset_override = Some(w);
            }
        }
        cx.notify();
    }

    pub(super) fn reset_traffic_zoom(&mut self, cx: &mut Context<Self>) {
        self.zoom_start = 0.0;
        self.zoom_end = 1.0;
        self.traffic_preset_override = None;
        cx.notify();
    }

    pub(super) fn toggle_traffic_app_expand(&mut self, key: String, cx: &mut Context<Self>) {
        if self.expanded_traffic_apps.remove(&key).is_none() {
            self.traffic_expand_seq = self.traffic_expand_seq.wrapping_add(1);
            self.expanded_traffic_apps
                .insert(key, self.traffic_expand_seq);
        }
        cx.notify();
    }

    pub(super) fn toggle_live_auto_refresh(&mut self, cx: &mut Context<Self>) {
        self.live_auto_refresh = !self.live_auto_refresh;
        self.live_poll_seq = self.live_poll_seq.wrapping_add(1);
        if self.live_auto_refresh && self.active_view == ActiveView::LiveTraffic {
            self.refresh_live_traffic_with_mode(true, cx);
            self.start_live_traffic_poller(cx);
        }
        cx.notify();
    }

    fn start_live_traffic_poller(&mut self, cx: &mut Context<Self>) {
        self.live_poll_seq = self.live_poll_seq.wrapping_add(1);
        let seq = self.live_poll_seq;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.active_view != ActiveView::LiveTraffic
                            || !app.live_auto_refresh
                            || app.live_poll_seq != seq
                        {
                            return false;
                        }
                        app.refresh_live_traffic_with_mode(true, cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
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

        let wait_ms = if is_error { 5200 } else { 3200 };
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
        let timer = cx.background_executor().timer(Duration::from_millis(2600));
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

    fn sync_floating_bar_state(&mut self) {
        self.rebuild_render_caches();
        let has_pending = !self.cached_pending_changes.is_empty();
        if has_pending && !self.had_pending_changes {
            self.floating_bar_seq = self.floating_bar_seq.wrapping_add(1);
        }
        self.had_pending_changes = has_pending;
    }

    // -------------------------------------------------------------------------
    // Inspector & Composer Management
    // -------------------------------------------------------------------------
    pub(super) fn select_rule_for_inspector(
        &mut self,
        rule_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rule) = self
            .workspace
            .rules
            .iter()
            .find(|r| r.id == rule_id)
            .cloned()
        else {
            return;
        };
        let changed =
            !self.inspector_open || self.inspector_mode != Some(InspectorMode::EditRule(rule.id));
        self.set_inspector_open(true, cx);
        self.inspector_mode = Some(InspectorMode::EditRule(rule.id));
        if changed {
            self.inspector_seq = self.inspector_seq.wrapping_add(1);
        }
        self.editing_rule_id = None;
        self.inspector_app_picker_open = false;
        self.edit_type = rule.rule_type;
        self.edit_group = rule.group.clone();
        self.edit_flags = rule.extra_flags.clone();
        self.edit_error = None;
        self.edit_value_input
            .update(cx, |inp, cx| inp.set_value(rule.value.clone(), window, cx));
        self.edit_note_input
            .update(cx, |inp, cx| inp.set_value(rule.note.clone(), window, cx));
        if rule.rule_type == RuleType::ProcessName {
            self.ensure_apps_scanned(cx);
        }
        cx.notify();
    }

    fn resync_selected_rule_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(InspectorMode::EditRule(rid)) = self.inspector_mode {
            if let Some(rule) = self.workspace.rules.iter().find(|r| r.id == rid).cloned() {
                self.edit_type = rule.rule_type;
                self.edit_group = rule.group.clone();
                self.edit_flags = rule.extra_flags.clone();
                self.edit_error = None;
                self.edit_value_input
                    .update(cx, |inp, cx| inp.set_value(rule.value, window, cx));
                self.edit_note_input
                    .update(cx, |inp, cx| inp.set_value(rule.note, window, cx));
            } else if let Some(first) = self.workspace.rules.first().cloned() {
                self.select_rule_for_inspector(first.id, window, cx);
            } else {
                self.inspector_mode = None;
            }
        }
    }

    pub(super) fn open_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_view = ActiveView::Routes;
        self.set_inspector_open(true, cx);
        self.inspector_mode = Some(InspectorMode::CreateRule);
        self.inspector_seq = self.inspector_seq.wrapping_add(1);
        self.composer_error = None;
        self.bundles_open = false;
        self.selected_bundle_id = None;
        self.inspector_app_picker_open = self.composer_type == RuleType::ProcessName;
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
        self.active_view = ActiveView::Routes;
        self.set_inspector_open(true, cx);
        self.inspector_mode = Some(InspectorMode::CreateRule);
        self.inspector_seq = self.inspector_seq.wrapping_add(1);
        self.composer_error = None;
        self.bundles_open = false;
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
            self.inspector_app_picker_open = true;
        } else {
            self.inspector_app_picker_open = false;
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
                self.composer_error = None;
                self.filter_group_id = None;
                self.kind_filter = RuleKindFilter::All;
                self.composer_value_input
                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                self.composer_note_input
                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                self.flash_highlight(clean.clone(), cx);
                if let Some(created) = self
                    .workspace
                    .rules
                    .iter()
                    .find(|r| {
                        r.rule_type == self.composer_type && r.value.eq_ignore_ascii_case(&clean)
                    })
                    .cloned()
                {
                    self.select_rule_for_inspector(created.id, window, cx);
                }
                let label = self.workspace.group_label(&self.composer_group);
                self.stage_change(format!("新增 {clean} →「{label}」"), cx);
            }
            Err(e) => {
                self.composer_error = Some(e);
                cx.notify();
            }
        }
    }

    pub(super) fn save_rule_edit(&mut self, cx: &mut Context<Self>) {
        let Some(InspectorMode::EditRule(rule_id)) = self.inspector_mode else {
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
                self.edit_error = None;
                self.flash_highlight(clean.clone(), cx);
                self.stage_change(format!("更新规则 {clean}"), cx);
            }
            Err(e) => {
                self.edit_error = Some(e);
                cx.notify();
            }
        }
    }

    // -------------------------------------------------------------------------
    // Batch Staging, Discard & Unified Publish (⌘S)
    // -------------------------------------------------------------------------
    pub(super) fn stage_change(&mut self, action: String, cx: &mut Context<Self>) {
        if self.busy || self.workspace.error.is_some() {
            self.workspace = self.saved.clone();
            self.sync_floating_bar_state();
            self.set_status(
                self.workspace
                    .error
                    .clone()
                    .unwrap_or_else(|| "正在发布中，请稍候再操作".into()),
                true,
                cx,
            );
            return;
        }
        self.sync_floating_bar_state();
        let pending_n = self.pending_changes().len();
        self.status_is_error = false;
        self.status_message = if pending_n == 0 {
            format!("{action} · 当前与已保存状态一致").into()
        } else if self.workspace.is_draft_mode {
            format!("{action} · 已暂存（共 {pending_n} 处，按 ⌘S 保存草稿）").into()
        } else {
            format!("{action} · 已暂存（共 {pending_n} 处待发布，按 ⌘S 发布）").into()
        };
        cx.notify();
    }

    pub(super) fn discard_staged_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.workspace.rules == self.saved.rules {
            return;
        }
        self.workspace.push_history();
        self.workspace.rules = self.saved.rules.clone();
        self.editing_rule_id = None;
        self.sync_floating_bar_state();
        self.resync_selected_rule_inputs(window, cx);
        self.set_status("已放弃所有未发布变更（可按 ⌘Z 恢复）", false, cx);
    }

    pub(super) fn publish_staged_changes(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.workspace.error.is_some() {
            self.set_status(
                self.workspace
                    .error
                    .clone()
                    .unwrap_or_else(|| "正在发布上一批变更，请稍候".into()),
                true,
                cx,
            );
            return;
        }
        let pending = self.pending_changes();
        if pending.is_empty() && self.workspace.rules == self.saved.rules {
            self.set_status("当前没有待发布的变更", false, cx);
            return;
        }
        let change_count = pending.len().max(1);

        if self.workspace.is_draft_mode {
            match self.workspace.save_draft_only() {
                Ok(()) => {
                    self.saved = self.workspace.clone();
                    self.sync_floating_bar_state();
                    self.set_status(
                        format!("已保存 {change_count} 处草稿变更（未修改线上 Surge）"),
                        false,
                        cx,
                    );
                }
                Err(e) => {
                    self.set_status(format!("保存草稿失败 · {e}"), true, cx);
                }
            }
            return;
        }

        let mut candidate = self.workspace.clone();
        let before = self.saved.rules.clone();
        self.busy = true;
        self.status_message = format!("正在备份、发布 {change_count} 处变更并核对 Surge…").into();
        self.status_is_error = false;
        cx.notify();

        let backups_port = Self::services(cx).backups;
        let task = cx.background_executor().spawn(async move {
            let result = candidate.publish(&before);
            (candidate, result, backups_port.list_backups())
        });
        cx.spawn(async move |this, cx| {
            let (candidate, result, backups) = task.await;
            let _ = this.update(cx, move |app, cx| {
                app.busy = false;
                app.backups = backups;
                app.backups_panel.invalidate_caches();
                match result {
                    Ok(routes) => {
                        app.workspace = candidate;
                        app.saved = app.workspace.clone();
                        app.sync_floating_bar_state();
                        let detail = routes
                            .first()
                            .map(|r| format!(" · {} → {}", r.query, r.final_node))
                            .unwrap_or_else(|| " · 配置已读回校验".into());
                        if !routes.is_empty() {
                            app.diag_history = routes;
                        }
                        app.set_status(format!("已发布 {change_count} 处变更{detail}"), false, cx);
                    }
                    Err(e) => {
                        if candidate.error.is_some() {
                            app.workspace = app.saved.clone();
                            app.workspace.error = candidate.error.clone();
                            app.saved = app.workspace.clone();
                        }
                        app.sync_floating_bar_state();
                        app.set_status(format!("发布失败 · {e}"), true, cx);
                    }
                }
            });
        })
        .detach();
    }

    // -------------------------------------------------------------------------
    // Debounced Async Live Surge Explanation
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
        let routing = Self::services(cx).routing;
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
                .spawn(async move { routing.explain_domain(&q_bg) })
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

    pub(super) fn refresh_live_traffic(&mut self, cx: &mut Context<Self>) {
        self.refresh_live_traffic_with_mode(false, cx);
    }

    fn refresh_live_traffic_with_mode(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.traffic_loading {
            return;
        }
        self.traffic_loading = true;
        if !silent {
            cx.notify();
        }
        let telemetry = Self::services(cx).telemetry;
        let task = cx.background_executor().spawn(async move {
            telemetry.fetch_dashboard(!silent)
        });
        cx.spawn(async move |this, cx| {
            let (snapshot, summary, stat_db, breakdown, hourly, usage) = task.await;
            let _ = this.update(cx, |app, cx| {
                app.traffic_loading = false;
                app.live_recent_window = snapshot.time_span_label();
                app.live_recent_req_count = snapshot.request_count;
                app.live_traffic = snapshot.groups;
                app.traffic_summary = summary;
                if !stat_db.is_empty() {
                    app.traffic_stat_db = stat_db;
                }
                if !breakdown.today.is_empty() || !breakdown.month.is_empty() {
                    app.process_breakdown = breakdown;
                }
                if hourly.is_some() {
                    app.hourly_traffic = hourly;
                }
                if !usage.is_empty() {
                    app.rule_usage = usage;
                    app.rebuild_render_caches();
                }
                if silent {
                    cx.notify();
                } else {
                    app.telemetry_seq = app.telemetry_seq.wrapping_add(1);
                    let w = app.traffic_preset_override.unwrap_or(TrafficWindow::Today);
                    let total_b = app.traffic_stat_db.global_pair(w).total();
                    let (_, count, _) = app.traffic_stat_db.top_processes(w, 24);
                    app.set_status(
                        format!(
                            "已刷新{}：{} 个活跃应用 · 合计 {}",
                            w.title_label(),
                            count,
                            format_bytes(total_b)
                        ),
                        false,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub(super) fn refresh_dns_latency(&mut self, cx: &mut Context<Self>) {
        let telemetry = Self::services(cx).telemetry;
        let task = cx
            .background_executor()
            .spawn(async move { telemetry.fetch_dns_latency() });
        cx.spawn(async move |this, cx| {
            let report = task.await;
            let _ = this.update(cx, |app, cx| {
                if report.is_some() {
                    app.dns_latency = report;
                    app.telemetry_seq = app.telemetry_seq.wrapping_add(1);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn refresh_external_resources(&mut self, cx: &mut Context<Self>) {
        self.start_resource_update(None, cx);
    }

    pub(super) fn run_group_latency_test(&mut self, group_id: String, cx: &mut Context<Self>) {
        if self.testing_group_id.is_some() {
            return;
        }
        self.testing_group_id = Some(group_id.clone());
        cx.notify();
        let gid = group_id.clone();
        let routing = Self::services(cx).routing;
        let task = cx
            .background_executor()
            .spawn(async move { routing.test_group_latency(&gid) });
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
        let routing = Self::services(cx).routing;
        let task = cx
            .background_executor()
            .spawn(async move { routing.explain_domain(&q) });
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
        self.create_backup_with_optional_note("", cx);
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_dark = !self.is_dark;
        sync_component_theme(self.is_dark, Some(window), cx);
        cx.notify();
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_view == ActiveView::Dns {
            self.host_undo(cx);
            return;
        }
        self.editing_rule_id = None;
        if self.workspace.undo() {
            self.resync_selected_rule_inputs(window, cx);
            self.stage_change("已撤销上一步操作".to_string(), cx);
        }
    }

    pub(super) fn copy_rules(&mut self, cx: &mut Context<Self>) {
        if self.workspace.error.is_some() {
            return;
        }
        let content = self.workspace.render_rules(false);
        cx.write_to_clipboard(ClipboardItem::new_string(content));
        self.set_status("已复制完整 [Rule]（含私有规则源，请勿分享）", false, cx);
    }

    pub(super) fn copy_single_rule(&mut self, line: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(line));
        self.set_status("已复制单条规则语法到剪贴板", false, cx);
    }

    pub(super) fn copy_text_value(
        &mut self,
        label: &str,
        value: String,
        cx: &mut Context<Self>,
    ) {
        if value.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
        self.set_status(format!("已复制{label}：{value}"), false, cx);
    }

    pub(super) fn copy_final_config(&mut self, cx: &mut Context<Self>) {
        let content = self.workspace.render_final_config(false);
        if content.is_empty() {
            self.set_status("最终配置不可用，请检查配置状态", true, cx);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(content));
        self.set_status(
            "已复制完整最终配置（含私有链接与节点凭据，请勿分享）",
            false,
            cx,
        );
    }

    pub(super) fn assign_query_to_group(
        &mut self,
        group_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        if let Some(r) = self
            .workspace
            .rules
            .iter()
            .find(|r| r.rule_type == rt && r.value.eq_ignore_ascii_case(&clean))
            .cloned()
        {
            self.select_rule_for_inspector(r.id, window, cx);
        }
        let label = self.workspace.group_label(&group_id);
        self.stage_change(format!("{clean} →「{label}」"), cx);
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
        self.stage_change(format!("{clean} →「{label}」"), cx);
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
            self.bundles_open = false;
            let label = self.workspace.group_label(&group_id);
            self.stage_change(
                format!(
                    "服务包「{}」({} 条) →「{label}」",
                    bundle.name,
                    bundle.rules.len()
                ),
                cx,
            );
        }
    }

    pub(super) fn move_rule(
        &mut self,
        rule_id: u64,
        group_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(val) = self.workspace.move_rule(rule_id, &group_id) {
            self.editing_rule_id = None;
            self.flash_highlight(val.clone(), cx);
            if self.inspector_mode == Some(InspectorMode::EditRule(rule_id)) {
                self.edit_group = group_id.clone();
                self.resync_selected_rule_inputs(window, cx);
            }
            let label = self.workspace.group_label(&group_id);
            self.stage_change(format!("{val} 切换至「{label}」"), cx);
        }
    }

    pub(super) fn toggle_rule(&mut self, rule_id: u64, cx: &mut Context<Self>) {
        if let Some((val, enabled)) = self.workspace.toggle_rule(rule_id) {
            let state = if enabled { "启用" } else { "暂停" };
            self.stage_change(format!("{val} 已{state}"), cx);
        }
    }

    pub(super) fn delete_rule(
        &mut self,
        rule_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(val) = self.workspace.delete_rule(rule_id) {
            if self.editing_rule_id == Some(rule_id) {
                self.editing_rule_id = None;
            }
            if self.inspector_mode == Some(InspectorMode::EditRule(rule_id)) {
                if let Some(next_rule) = self.workspace.rules.first().cloned() {
                    self.select_rule_for_inspector(next_rule.id, window, cx);
                } else {
                    self.inspector_mode = None;
                }
            }
            self.stage_change(format!("移除 {val}"), cx);
        }
    }

    fn index_app_icons(&mut self) {
        let mut map = HashMap::new();
        for app in &self.installed_apps {
            let Some(png) = &app.icon_png else {
                continue;
            };
            let img = Arc::new(Image::from_bytes(ImageFormat::Png, png.clone()));
            let stem = app
                .bundle_path
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .trim_end_matches(".app")
                .to_lowercase();
            for key in [
                app.bundle_path.to_lowercase(),
                app.name.to_lowercase(),
                app.executable.to_lowercase(),
                app.bundle_id.to_lowercase(),
                stem,
            ] {
                if !key.is_empty() {
                    map.entry(key).or_insert_with(|| img.clone());
                }
            }
        }
        self.app_icons = map;
        self.rebuild_render_caches();
    }

    pub(super) fn resolve_app_icon(&self, raw: &str) -> Option<Arc<Image>> {
        for key in app_icon_lookup_keys(raw) {
            if let Some(img) = self.app_icons.get(&key) {
                return Some(img.clone());
            }
        }
        None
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
                app.index_app_icons();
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
                app.index_app_icons();
                app.apps_loaded = true;
                app.apps_scanning = false;
                app.set_status(
                    format!(
                        "已扫描 {} 个本机 App（加载 {} 个图标）",
                        app.installed_apps.len(),
                        app.installed_apps
                            .iter()
                            .filter(|a| a.icon_png.is_some())
                            .count()
                    ),
                    false,
                    cx,
                );
            });
        })
        .detach();
    }

    // -------------------------------------------------------------------------
    // Sidebar (Designs 1, 2 & 3 fusion — traffic lights, borderless brand,
    // profile chip, grouped nav with ⌘1..⌘8, bottom connection & theme card)
    // -------------------------------------------------------------------------
}


impl Render for SurgePilotApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);

        let body: AnyElement = match self.active_view {
            ActiveView::Routes => self.render_routes_view(cx).into_any_element(),
            ActiveView::LiveTraffic => self.render_live_traffic_view(cx).into_any_element(),
            ActiveView::Dns => self.render_dns(cx).into_any_element(),
            ActiveView::Groups => self.render_groups_view(cx).into_any_element(),
            ActiveView::Diagnostics => self.render_diagnostics_view(cx).into_any_element(),
            ActiveView::Subscriptions => self.render_subscriptions_view(cx).into_any_element(),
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

        let floating_draft = self.render_floating_draft_bar(p, cx);
        let toast = self.render_toast(p, cx);
        let readonly_banner = self.render_readonly_banner(p);
        let export_modal = self.render_export_modal(p, cx);
        let import_modal = self.render_import_modal(p, cx);
        let mihomo_core_modal = self.render_mihomo_core_modal(p, cx);
        let group_source_modal = self.render_group_source_modal(p, cx);
        let app_update_modal = self
            .app_update_modal
            .read(cx)
            .is_open()
            .then(|| self.app_update_modal.clone().into_any_element());

        h_flex()
            .key_context("SurgePilot")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                if this.active_view == ActiveView::Dns {
                    let h = this.dns.query.read(cx).focus_handle(cx);
                    window.focus(&h, cx);
                } else if this.active_view == ActiveView::Subscriptions {
                    let h = this.subs.query.read(cx).focus_handle(cx);
                    window.focus(&h, cx);
                } else if this.active_view == ActiveView::ChangesAndBackups {
                    let h = this.backups_panel.query.read(cx).focus_handle(cx);
                    window.focus(&h, cx);
                } else {
                    this.switch_view(ActiveView::Routes, cx);
                    let h = this.search_input.read(cx).focus_handle(cx);
                    window.focus(&h, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NewRule, window, cx| {
                if this.active_view == ActiveView::Dns {
                    this.open_dns_create_drawer(window, cx);
                } else {
                    this.open_composer(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PublishChanges, _, cx| {
                if this.active_view == ActiveView::Dns && this.dns.has_draft() {
                    this.host_publish_draft(cx);
                } else {
                    this.publish_staged_changes(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &UndoAction, window, cx| {
                this.undo(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleInspector, window, cx| {
                if this.active_view == ActiveView::Routes {
                    this.toggle_inspector(window, cx);
                } else if this.active_view == ActiveView::Dns {
                    this.toggle_dns_drawer(cx);
                } else if this.active_view == ActiveView::Subscriptions {
                    this.subs.replacement = None;
                    this.subs.inspector_open = !this.subs.inspector_open;
                    if this.subs.inspector_open {
                        if let Some(sel) = this.current_selected_resource().cloned() {
                            this.subs.ensure_preview_loaded(&sel);
                        }
                    }
                    cx.notify();
                } else if this.active_view == ActiveView::ChangesAndBackups {
                    this.backups_panel.inspector_open = !this.backups_panel.inspector_open;
                    if this.backups_panel.inspector_open {
                        if let Some(sel) = this.current_selected_backup().cloned() {
                            let prof = this.workspace.active_profile_name.clone();
                            this.backups_panel.ensure_diff_loaded(&sel, &prof);
                        }
                    }
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &CheckUpdates, window, cx| {
                this.open_app_update_modal(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTheme, window, cx| {
                this.toggle_theme(window, cx);
            }))
            .on_action(cx.listener(|this, _: &DismissOverlay, window, cx| {
                if this.group_source_modal.is_some() {
                    this.close_group_source_modal(cx);
                    return;
                }
                if this.app_update_modal.read(cx).is_open() {
                    this.close_app_update_modal(cx);
                    return;
                }
                if this.mihomo_core_panel.open {
                    this.close_mihomo_core_modal(cx);
                    return;
                }
                if this.import_panel.open {
                    this.close_import_modal(cx);
                    return;
                }
                if this.export_panel.open {
                    this.close_export_modal(cx);
                    return;
                }
                if this.bundles_open {
                    this.bundles_open = false;
                    this.selected_bundle_id = None;
                } else if this.editing_rule_id.is_some() {
                    this.editing_rule_id = None;
                } else if this.active_view == ActiveView::Dns && this.dns.drawer_open {
                    this.set_dns_drawer_open(false, cx);
                } else if this.active_view == ActiveView::Subscriptions && this.subs.inspector_open
                {
                    if this.subs.replacement.take().is_none() {
                        this.subs.inspector_open = false;
                    }
                } else if this.active_view == ActiveView::ChangesAndBackups {
                    if this.backups_panel.note_composer_open {
                        this.backups_panel.note_composer_open = false;
                    } else if this.backups_panel.confirm_restore
                        || this.backups_panel.confirm_delete
                        || this.backups_panel.confirm_prune
                    {
                        this.backups_panel.confirm_restore = false;
                        this.backups_panel.confirm_delete = false;
                        this.backups_panel.confirm_prune = false;
                    } else if this.backups_panel.inspector_open {
                        this.backups_panel.inspector_open = false;
                    } else {
                        window.focus(&this.focus_handle, cx);
                    }
                } else if this.inspector_open {
                    this.set_inspector_open(false, cx);
                } else {
                    window.focus(&this.focus_handle, cx);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SwitchView1, _, cx| {
                this.switch_view(ActiveView::Routes, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView2, _, cx| {
                this.switch_view(ActiveView::LiveTraffic, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView3, _, cx| {
                this.switch_view(ActiveView::Dns, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView4, _, cx| {
                this.switch_view(ActiveView::Groups, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView5, _, cx| {
                this.switch_view(ActiveView::Diagnostics, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView6, _, cx| {
                this.switch_view(ActiveView::Subscriptions, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView7, _, cx| {
                this.switch_view(ActiveView::ChangesAndBackups, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView8, _, cx| {
                this.switch_view(ActiveView::FinalConfig, cx);
            }))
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
                    .relative()
                    .bg(p.canvas)
                    .child(self.render_toolbar(p, cx))
                    .children(readonly_banner)
                    .child(animated_body)
                    .children(floating_draft)
                    .children(toast),
            )
            .children(export_modal)
            .children(import_modal)
            .children(mihomo_core_modal)
            .children(group_source_modal)
            .children(app_update_modal)
    }
}
