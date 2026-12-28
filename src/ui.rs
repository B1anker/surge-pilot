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

use crate::apps::{InstalledApp, app_icon_lookup_keys, discover_installed_apps};
use crate::surge::{
    AppTrafficGroup, BackupEntry, ChangeItem, DnsLatencyReport, ExternalResource,
    HourlyTrafficReport, OverrideRule, PolicyGroup, ProcessTrafficBreakdown, RecentTrafficSnapshot,
    RouteExplain, RuleType, RuleUsageStat, SERVICE_BUNDLES, SurgeWorkspace, TrafficStatDb,
    TrafficSummary, TrafficWindow, build_rule_hits_index, display_process_name,
    ensure_traffic_recorder, explain_domain_via_cli, fetch_dns_latency,
    fetch_external_resources_with_groups, fetch_hourly_traffic, fetch_live_traffic_snapshot,
    fetch_process_host_breakdown, fetch_rule_usage, fetch_traffic_dashboard,
    fetch_traffic_stat_db, fetch_traffic_summary, format_bytes, format_rate,
    has_surge_cli, list_backups, normalize_input, rule_has_flag, rule_process_value, set_rule_flag,
    test_policy_group_latency, update_external_resources,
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
use style::{
    Palette, animated_floating_bar, animated_toast, animated_view, breathing_dot, color_dot,
    kbd_badge, spinning_icon, sync_component_theme,
};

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
    app_update_panel: app_update::AppUpdatePanel,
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
    pub fn new(workspace: SurgeWorkspace, window: &mut Window, cx: &mut Context<Self>) -> Self {
        ensure_traffic_recorder();
        sync_component_theme(false, Some(window), cx);
        let focus_handle = cx.focus_handle();

        let surge_cli_ready = has_surge_cli();
        let recent_snapshot = if surge_cli_ready {
            fetch_live_traffic_snapshot()
        } else {
            RecentTrafficSnapshot::default()
        };
        let live_recent_window = recent_snapshot.time_span_label();
        let live_recent_req_count = recent_snapshot.request_count;
        let live_traffic = recent_snapshot.groups;
        let traffic_summary = if surge_cli_ready {
            fetch_traffic_summary()
        } else {
            None
        };
        let traffic_stat_db = if surge_cli_ready {
            fetch_traffic_stat_db()
        } else {
            TrafficStatDb::default()
        };
        let process_breakdown = if surge_cli_ready {
            fetch_process_host_breakdown()
        } else {
            ProcessTrafficBreakdown::default()
        };
        let hourly_traffic = if surge_cli_ready {
            fetch_hourly_traffic()
        } else {
            None
        };
        let dns_latency = if surge_cli_ready {
            fetch_dns_latency()
        } else {
            None
        };
        let rule_usage = if surge_cli_ready {
            fetch_rule_usage()
        } else {
            Vec::new()
        };
        let external_resources =
            fetch_external_resources_with_groups(&workspace.active_profile_name, &workspace.groups);
        let backups = list_backups();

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
            app_update_panel: app_update::AppUpdatePanel::new(window, cx),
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

        let task = cx.background_executor().spawn(async move {
            let result = candidate.publish(&before);
            (candidate, result, list_backups())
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
        let task = cx.background_executor().spawn(async move {
            fetch_traffic_dashboard(!silent)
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
        let task = cx
            .background_executor()
            .spawn(async move { fetch_dns_latency() });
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
    fn render_sidebar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let active_rule_count = self.workspace.rules.iter().filter(|r| r.enabled).count();
        let total_rule_count = self.workspace.rules.len();
        let pending_count = self.pending_changes().len();

        let nav_groups: [(
            &str,
            &[(ActiveView, &str, &str, IconName, &str, Option<String>, bool)],
        ); 3] = [
            (
                "路由与网络",
                &[
                    (
                        ActiveView::Routes,
                        "nav-routes",
                        "路由规则",
                        IconName::Network,
                        "⌘1",
                        Some(total_rule_count.to_string()),
                        false,
                    ),
                    (
                        ActiveView::LiveTraffic,
                        "nav-traffic",
                        "实时流量",
                        IconName::Globe,
                        "⌘2",
                        if self.live_traffic.is_empty() {
                            None
                        } else {
                            Some(self.live_traffic.len().to_string())
                        },
                        false,
                    ),
                    (
                        ActiveView::Dns,
                        "nav-dns",
                        "DNS & Host",
                        IconName::HardDrive,
                        "⌘3",
                        None,
                        false,
                    ),
                ],
            ),
            (
                "策略与诊断",
                &[
                    (
                        ActiveView::Groups,
                        "nav-groups",
                        "策略组",
                        IconName::LayoutDashboard,
                        "⌘4",
                        Some(self.workspace.groups.len().to_string()),
                        false,
                    ),
                    (
                        ActiveView::Diagnostics,
                        "nav-diag",
                        "路由诊断",
                        IconName::Inspector,
                        "⌘5",
                        None,
                        false,
                    ),
                    (
                        ActiveView::Subscriptions,
                        "nav-subs",
                        "订阅与规则集",
                        IconName::RefreshCw,
                        "⌘6",
                        if self.external_resources.is_empty() {
                            None
                        } else {
                            Some(self.external_resources.len().to_string())
                        },
                        false,
                    ),
                ],
            ),
            (
                "配置与版本",
                &[
                    (
                        ActiveView::ChangesAndBackups,
                        "nav-changes",
                        "草稿与变更",
                        IconName::GalleryVerticalEnd,
                        "⌘7",
                        if pending_count > 0 {
                            Some(pending_count.to_string())
                        } else if !self.backups.is_empty() {
                            Some(self.backups.len().to_string())
                        } else {
                            None
                        },
                        pending_count > 0,
                    ),
                    (
                        ActiveView::FinalConfig,
                        "nav-final",
                        "最终配置",
                        IconName::FileText,
                        "⌘8",
                        None,
                        false,
                    ),
                ],
            ),
        ];

        // Exact Y offsets matching fixed section headers (22px), rows (32px),
        // row gap (2px), and section gap (14px) for smooth physical spring pill glide.
        let active_pill_y = match self.active_view {
            ActiveView::Routes => px(24.),
            ActiveView::LiveTraffic => px(58.),
            ActiveView::Dns => px(92.),
            ActiveView::Groups => px(162.),
            ActiveView::Diagnostics => px(196.),
            ActiveView::Subscriptions => px(230.),
            ActiveView::ChangesAndBackups => px(300.),
            ActiveView::FinalConfig => px(334.),
        };

        let nav_sections: Vec<AnyElement> = nav_groups
            .into_iter()
            .map(|(section_title, items)| {
                let rows: Vec<_> = items
                    .iter()
                    .map(
                        |(view, id_str, title, icon_name, shortcut, badge, highlight_badge)| {
                            let view = *view;
                            let is_active = self.active_view == view;
                            let highlight_badge = *highlight_badge;
                            h_flex()
                                .id(*id_str)
                                .test_support()
                                .w_full()
                                .h(px(32.))
                                .px_2p5()
                                .rounded_lg()
                                .items_center()
                                .justify_between()
                                .relative()
                                .cursor_pointer()
                                .when(is_active, |el| {
                                    el.text_color(if p.is_dark { p.fg } else { p.accent })
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .when(!is_active, |el| {
                                    el.text_color(p.fg_secondary)
                                        .hover(move |s| {
                                            s.bg(if p.is_dark {
                                                p.surface_subtle.opacity(0.55)
                                            } else {
                                                hsla(220.0 / 360.0, 0.14, 0.14, 0.045)
                                            })
                                            .text_color(p.fg)
                                        })
                                        .active(move |s| s.bg(p.surface_active))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.switch_view(view, cx);
                                }))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(
                                            Icon::new(icon_name.clone()).size(px(14.5)).text_color(
                                                if is_active { p.accent } else { p.fg_muted },
                                            ),
                                        )
                                        .child(div().text_size(px(13.)).truncate().child(*title)),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .when_some(badge.clone(), |el, b| {
                                            el.child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .px_1p5()
                                                    .py(px(1.))
                                                    .rounded_full()
                                                    .font_weight(if highlight_badge || is_active {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::MEDIUM
                                                    })
                                                    .bg(if highlight_badge {
                                                        p.accent
                                                    } else if is_active {
                                                        p.accent.opacity(if p.is_dark {
                                                            0.22
                                                        } else {
                                                            0.15
                                                        })
                                                    } else {
                                                        hsla(0., 0., 0., 0.)
                                                    })
                                                    .text_color(if highlight_badge {
                                                        p.accent_fg
                                                    } else if is_active {
                                                        p.accent
                                                    } else {
                                                        p.fg_muted
                                                    })
                                                    .child(b),
                                            )
                                        })
                                        .when(!highlight_badge, |el| {
                                            el.child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(p.fg_muted.opacity(0.65))
                                                    .child(*shortcut),
                                            )
                                        }),
                                )
                        },
                    )
                    .collect();

                v_flex()
                    .gap(px(2.))
                    .child(
                        div()
                            .h(px(22.))
                            .px_2p5()
                            .flex()
                            .items_center()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg_muted.opacity(0.8))
                            .child(section_title),
                    )
                    .children(rows)
                    .into_any_element()
            })
            .collect();

        let (mode_label, mode_color) = if self.workspace.error.is_some() {
            ("只读模式", p.danger)
        } else if self.workspace.is_draft_mode {
            ("仅草稿", p.warning)
        } else if self.busy {
            ("发布中…", p.accent)
        } else if pending_count > 0 {
            ("有待发布变更", p.warning)
        } else if self.workspace.detached() {
            ("已连接 · 独立规则", p.success)
        } else {
            ("已连接 · 正式模式", p.success)
        };

        let profile_name = if self.workspace.active_profile_name.is_empty() {
            "未检测到配置".to_string()
        } else {
            self.workspace.active_profile_name.clone()
        };
        let mono = cx.theme().mono_font_family.clone();

        v_flex()
            .w(px(224.))
            .h_full()
            .flex_shrink_0()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.border)
            .justify_between()
            .child(
                v_flex()
                    .w_full()
                    // Native traffic-light drag strip (macOS only; Windows has a native title bar
                    // and HTCAPTION hit-testing prevents clicks on client content inside the area).
                    .child(
                        div()
                            .w_full()
                            .h(px(40.))
                            .flex_shrink_0()
                            .when(cfg!(target_os = "macos"), |el| {
                                el.window_control_area(WindowControlArea::Drag)
                            }),
                    )
                    // Brand header + Active Profile chip + Navigation
                    .child(
                        v_flex()
                            .px_3()
                            .gap_3p5()
                            // Clean borderless brand block (Designs 1 & 3)
                            .child(
                                h_flex()
                                    .px_1()
                                    .items_center()
                                    .gap_2p5()
                                    .when(cfg!(target_os = "macos"), |el| {
                                        el.window_control_area(WindowControlArea::Drag)
                                    })
                                    .child(
                                        img(self.app_icon.clone())
                                            .w(px(28.))
                                            .h(px(28.))
                                            .rounded_lg()
                                            .flex_shrink_0(),
                                    )
                                    .child(
                                        v_flex()
                                            .gap(px(1.))
                                            .min_w_0()
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(p.fg)
                                                            .child("Surge Pilot"),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .id("sb-version-update-btn")
                                                            .test_support()
                                                            .items_center()
                                                            .gap_1()
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_md()
                                                            .cursor_pointer()
                                                            .hover(move |s| s.bg(p.accent_soft))
                                                            .on_click(cx.listener(|this, _, window, cx| {
                                                                this.open_app_update_modal(window, cx);
                                                            }))
                                                            .child(
                                                                div()
                                                                    .text_size(px(10.))
                                                                    .text_color(if self.app_update_panel.update_info.is_some() {
                                                                        p.accent
                                                                    } else {
                                                                        p.fg_muted
                                                                    })
                                                                    .child(if self.app_update_panel.update_info.is_some() {
                                                                        format!("v{APP_VERSION} 可更新")
                                                                    } else {
                                                                        format!("v{APP_VERSION}")
                                                                    }),
                                                            )
                                                            .when(self.app_update_panel.update_info.is_some(), |el| {
                                                                el.child(
                                                                    div()
                                                                        .w(px(5.))
                                                                        .h(px(5.))
                                                                        .rounded_full()
                                                                        .bg(p.accent),
                                                                )
                                                            }),
                                                    ),
                                            )
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .when(self.busy, |el| {
                                                        el.child(spinning_icon(
                                                            "sb-busy-spin",
                                                            px(10.),
                                                            mode_color,
                                                        ))
                                                    })
                                                    .when(!self.busy, |el| {
                                                        el.child(breathing_dot(
                                                            "sb-mode-dot",
                                                            px(5.),
                                                            mode_color,
                                                        ))
                                                    })
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(mode_color)
                                                            .truncate()
                                                            .child(mode_label),
                                                    ),
                                            ),
                                    ),
                            )
                            // Active Profile Chip (Design 2)
                            .child(
                                h_flex()
                                    .w_full()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded_lg()
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.border)
                                    .justify_between()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .min_w_0()
                                            .child(color_dot(
                                                if self.workspace.error.is_some() {
                                                    p.danger
                                                } else if self.workspace.is_draft_mode {
                                                    p.warning
                                                } else {
                                                    p.success
                                                },
                                                px(6.),
                                            ))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.fg)
                                                    .truncate()
                                                    .child(profile_name),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(p.surface_subtle)
                                            .text_color(p.fg_muted)
                                            .flex_shrink_0()
                                            .child(if self.workspace.detached() {
                                                "独立"
                                            } else if self.workspace.is_draft_mode {
                                                "草稿"
                                            } else {
                                                "内联"
                                            }),
                                    ),
                            )
                            // Grouped navigation with smooth physical spring sliding pill
                            .child(
                                div()
                                    .w_full()
                                    .relative()
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(32.))
                                            .rounded_lg()
                                            .bg(if p.is_dark {
                                                p.surface_subtle
                                            } else {
                                                p.accent_soft
                                            })
                                            .border_1()
                                            .border_color(if p.is_dark {
                                                p.border_strong
                                            } else {
                                                p.accent.opacity(0.18)
                                            })
                                            .absolute()
                                            .left_0()
                                            .child(
                                                div()
                                                    .w(px(3.))
                                                    .h(px(16.))
                                                    .rounded_full()
                                                    .bg(p.accent)
                                                    .absolute()
                                                    .left(px(0.))
                                                    .top(px(7.)),
                                            )
                                            .with_spring(
                                                "sidebar-nav-spring-pill",
                                                SpringAnimation::new(SpringConfig::new(
                                                    420.0, 32.0, 1.0,
                                                ))
                                                .with_epsilon(0.5)
                                                .to(active_pill_y),
                                                |el, top| el.top(top),
                                            ),
                                    )
                                    .child(v_flex().gap(px(14.)).children(nav_sections)),
                            ),
                    ),
            )
            // Compact Connection & Theme Card (Designs 1 & 2)
            .child(
                v_flex().p_3().child(
                    v_flex()
                        .w_full()
                        .p_2p5()
                        .gap_1p5()
                        .rounded_xl()
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(if self.surge_cli_ready {
                                            breathing_dot("sb-cli-dot", px(5.), p.success)
                                                .into_any_element()
                                        } else {
                                            color_dot(p.fg_muted.opacity(0.5), px(5.5))
                                                .into_any_element()
                                        })
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg)
                                                .child(if self.surge_cli_ready {
                                                    "Surge CLI 已连接"
                                                } else {
                                                    "离线模式"
                                                }),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .id("sb-toggle-theme")
                                        .test_support()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(p.border)
                                        .bg(p.surface_subtle)
                                        .items_center()
                                        .gap_1()
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .text_color(p.fg_secondary)
                                        .hover(move |s| {
                                            s.bg(p.surface_hover)
                                                .text_color(p.fg)
                                                .border_color(p.border_strong)
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.toggle_theme(window, cx)
                                        }))
                                        .child(
                                            Icon::new(if self.is_dark {
                                                IconName::Sun
                                            } else {
                                                IconName::Moon
                                            })
                                            .size(px(11.5))
                                            .text_color(if self.is_dark {
                                                p.warning
                                            } else {
                                                p.accent
                                            }),
                                        )
                                        .child(if self.is_dark { "浅色" } else { "暗黑" }),
                                ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .child(div().text_size(px(11.)).text_color(p.fg_muted).child(
                                    if let Some(ref ts) = self.traffic_summary {
                                        format!(
                                            "↓ {} · ↑ {}",
                                            format_rate(ts.down_rate_bps),
                                            format_rate(ts.up_rate_bps)
                                        )
                                    } else {
                                        format!(
                                            "启用 {active_rule_count} / {total_rule_count} 条规则"
                                        )
                                    },
                                ))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.fg_muted)
                                        .child(format!("{active_rule_count}/{total_rule_count}")),
                                ),
                        )
                        .when_some(self.hourly_traffic.as_ref(), |el, ht| {
                            let total = ht.total_today_bytes();
                            let proxied = ht.total_proxied_bytes();
                            let direct = ht.total_direct_bytes();
                            let sum = proxied.saturating_add(direct).max(1);
                            let proxy_frac = (proxied as f32 / sum as f32).clamp(0.06, 0.94);
                            let dns_hint = self
                                .dns_latency
                                .as_ref()
                                .map(|d| format!("DNS {}ms", d.median_ms))
                                .unwrap_or_default();
                            el.when(total > 0, |inner| {
                                inner
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .h(px(3.5))
                                            .mt_0p5()
                                            .rounded_full()
                                            .bg(p.success.opacity(0.65))
                                            .overflow_hidden()
                                            .child(
                                                div().h_full().w(relative(proxy_frac)).bg(p.accent),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_size(px(10.))
                                                    .font_family(mono.clone())
                                                    .text_color(p.fg_muted)
                                                    .child(format!("今日 {}", format_bytes(total))),
                                            )
                                            .when(!dns_hint.is_empty(), |d_el| {
                                                d_el.child(
                                                    div()
                                                        .text_size(px(10.))
                                                        .font_family(mono.clone())
                                                        .text_color(p.fg_muted)
                                                        .child(dns_hint),
                                                )
                                            }),
                                    )
                            })
                        }),
                ),
            )
    }

    // -------------------------------------------------------------------------
    // Unified Single-Row Draggable Top Toolbar (Designs 1, 2 & 3)
    // -------------------------------------------------------------------------
    fn render_toolbar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let undo_len = if self.active_view == ActiveView::Dns {
            self.dns.history.len()
        } else {
            self.workspace.history.len()
        };
        let raw_query = self.search_input.read(cx).value().trim().to_string();
        let dns_query = self.dns.query.read(cx).value().trim().to_string();
        let subs_query = self.subs.query.read(cx).value().trim().to_string();
        let backups_query = self.backups_panel.query.read(cx).value().trim().to_string();

        let (crumb_parent, crumb_current) = match self.active_view {
            ActiveView::Routes => ("路由", "个人分流规则"),
            ActiveView::LiveTraffic => ("网络", "实时流量"),
            ActiveView::Dns => ("网络", "DNS 与 Host"),
            ActiveView::Groups => ("策略", "策略组与测速"),
            ActiveView::Diagnostics => ("诊断", "路由命中查询"),
            ActiveView::Subscriptions => ("订阅", "机场与外部规则集"),
            ActiveView::ChangesAndBackups => ("版本", "草稿与配置备份"),
            ActiveView::FinalConfig => ("配置", "最终生效配置"),
        };

        let search_bar: AnyElement = match self.active_view {
            ActiveView::Routes => h_flex()
                .flex_1()
                .max_w(px(440.))
                .h(px(32.))
                .items_center()
                .gap_1p5()
                .pl_2p5()
                .pr_2()
                .rounded_lg()
                .border_1()
                .border_color(if !raw_query.is_empty() {
                    p.accent.opacity(0.6)
                } else {
                    p.border_strong
                })
                .bg(p.surface_subtle)
                .child(Icon::new(IconName::Search).size(px(13.5)).text_color(
                    if !raw_query.is_empty() {
                        p.accent
                    } else {
                        p.fg_muted
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.search_input).appearance(false)),
                )
                .when(!raw_query.is_empty(), |el| {
                    el.child(
                        div()
                            .id("tb-clear-search")
                            .test_support()
                            .w(px(18.))
                            .h(px(18.))
                            .rounded_full()
                            .bg(p.surface_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(p.fg_muted)
                            .hover(move |s| s.text_color(p.fg).bg(p.border_strong))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.diag_loading_query = None;
                                this.new_rule_type = RuleType::DomainSuffix;
                                this.search_input
                                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Close).size(px(10.))),
                    )
                })
                .when(raw_query.is_empty(), |el| el.child(kbd_badge("⌘K", p)))
                .into_any_element(),
            ActiveView::Dns => h_flex()
                .flex_1()
                .max_w(px(440.))
                .h(px(32.))
                .items_center()
                .gap_1p5()
                .pl_2p5()
                .pr_2()
                .rounded_lg()
                .border_1()
                .border_color(if !dns_query.is_empty() {
                    p.accent.opacity(0.6)
                } else {
                    p.border_strong
                })
                .bg(p.surface_subtle)
                .child(Icon::new(IconName::Search).size(px(13.5)).text_color(
                    if !dns_query.is_empty() {
                        p.accent
                    } else {
                        p.fg_muted
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.dns.query).appearance(false)),
                )
                .when(!dns_query.is_empty(), |el| {
                    el.child(
                        div()
                            .id("tb-clear-dns-search")
                            .test_support()
                            .w(px(18.))
                            .h(px(18.))
                            .rounded_full()
                            .bg(p.surface_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(p.fg_muted)
                            .hover(move |s| s.text_color(p.fg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dns
                                    .query
                                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Close).size(px(10.))),
                    )
                })
                .when(dns_query.is_empty(), |el| el.child(kbd_badge("⌘K", p)))
                .into_any_element(),
            ActiveView::Subscriptions => h_flex()
                .flex_1()
                .max_w(px(400.))
                .h(px(30.))
                .items_center()
                .gap_1p5()
                .px_2p5()
                .rounded_lg()
                .border_1()
                .border_color(if !subs_query.is_empty() {
                    p.accent.opacity(0.6)
                } else {
                    p.border_strong
                })
                .bg(p.surface_subtle)
                .child(Icon::new(IconName::Search).size(px(13.5)).text_color(
                    if !subs_query.is_empty() {
                        p.accent
                    } else {
                        p.fg_muted
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.subs.query).appearance(false)),
                )
                .when(!subs_query.is_empty(), |el| {
                    el.child(
                        div()
                            .id("tb-clear-subs-search")
                            .test_support()
                            .w(px(18.))
                            .h(px(18.))
                            .rounded_full()
                            .bg(p.surface_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(p.fg_muted)
                            .hover(move |s| s.text_color(p.fg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.subs
                                    .query
                                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Close).size(px(10.))),
                    )
                })
                .when(subs_query.is_empty(), |el| el.child(kbd_badge("⌘K", p)))
                .into_any_element(),
            ActiveView::ChangesAndBackups => h_flex()
                .flex_1()
                .max_w(px(400.))
                .h(px(30.))
                .items_center()
                .gap_1p5()
                .px_2p5()
                .rounded_lg()
                .border_1()
                .border_color(if !backups_query.is_empty() {
                    p.accent.opacity(0.6)
                } else {
                    p.border_strong
                })
                .bg(p.surface_subtle)
                .child(Icon::new(IconName::Search).size(px(13.5)).text_color(
                    if !backups_query.is_empty() {
                        p.accent
                    } else {
                        p.fg_muted
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.backups_panel.query).appearance(false)),
                )
                .when(!backups_query.is_empty(), |el| {
                    el.child(
                        div()
                            .id("tb-clear-bk-search")
                            .test_support()
                            .w(px(18.))
                            .h(px(18.))
                            .rounded_full()
                            .bg(p.surface_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(p.fg_muted)
                            .hover(move |s| s.text_color(p.fg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.backups_panel
                                    .query
                                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Close).size(px(10.))),
                    )
                })
                .when(backups_query.is_empty(), |el| el.child(kbd_badge("⌘K", p)))
                .into_any_element(),
            _ => h_flex()
                .id("tb-jump-search")
                .test_support()
                .flex_1()
                .max_w(px(320.))
                .h(px(30.))
                .items_center()
                .justify_between()
                .px_2p5()
                .rounded_lg()
                .border_1()
                .border_color(p.border)
                .bg(p.surface_subtle)
                .cursor_pointer()
                .hover(move |s| s.border_color(p.border_strong).bg(p.surface_hover))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.switch_view(ActiveView::Routes, cx);
                    let handle = this.search_input.read(cx).focus_handle(cx);
                    window.focus(&handle, cx);
                }))
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Icon::new(IconName::Search)
                                .size(px(13.))
                                .text_color(p.fg_muted),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .child("搜索规则、App 或域名…"),
                        ),
                )
                .child(kbd_badge("⌘K", p))
                .into_any_element(),
        };

        let is_creating =
            self.inspector_open && self.inspector_mode == Some(InspectorMode::CreateRule);

        h_flex()
            .w_full()
            .h(px(52.))
            .flex_shrink_0()
            .px_4()
            .gap_3()
            .justify_between()
            .items_center()
            .bg(p.surface)
            .border_b_1()
            .border_color(p.border)
            // On Windows an OS title bar is drawn, so keep the toolbar in the client area
            // (HTCLIENT) — marking it Drag makes WM_NCHITTEST return HTCAPTION and breaks clicks.
            .when(cfg!(target_os = "macos"), |el| {
                el.window_control_area(WindowControlArea::Drag)
            })
            // Left Breadcrumb
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_muted)
                            .child(crumb_parent),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.fg_muted.opacity(0.45))
                            .child("/"),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child(crumb_current),
                    ),
            )
            // Centered Pill Search
            .child(search_bar)
            // Right Actions
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .when(self.active_view == ActiveView::Routes, |el| {
                        el.child(
                            h_flex()
                                .id("tb-toggle-bundles")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(if self.bundles_open {
                                    p.accent
                                } else {
                                    p.border_strong
                                })
                                .bg(if self.bundles_open {
                                    p.accent_soft
                                } else {
                                    p.surface
                                })
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if self.bundles_open {
                                    p.accent
                                } else {
                                    p.fg_secondary
                                })
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(p.surface_hover)
                                        .text_color(p.fg)
                                        .border_color(p.border_strong)
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.bundles_open = !this.bundles_open;
                                    if !this.bundles_open {
                                        this.selected_bundle_id = None;
                                    }
                                    cx.notify();
                                }))
                                .child(Icon::new(IconName::Star).size(px(12.)).text_color(
                                    if self.bundles_open {
                                        p.accent
                                    } else {
                                        p.fg_muted
                                    },
                                ))
                                .child("服务包"),
                        )
                        .child(
                            h_flex()
                                .id("tb-new-rule")
                                .test_support()
                                .h(px(30.))
                                .px_3()
                                .rounded_lg()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .when(!is_creating, |el| {
                                    el.bg(p.primary_bg())
                                        .text_color(p.accent_fg)
                                        .shadow(p.accent_shadows())
                                        .hover(move |s| s.bg(p.primary_bg_hover()))
                                })
                                .when(is_creating, |el| {
                                    el.bg(p.accent_soft)
                                        .border_1()
                                        .border_color(p.accent.opacity(0.5))
                                        .text_color(p.accent)
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.inspector_open
                                        && this.inspector_mode == Some(InspectorMode::CreateRule)
                                    {
                                        this.set_inspector_open(false, cx);
                                    } else {
                                        this.open_composer(window, cx);
                                    }
                                }))
                                .child(
                                    Icon::new(IconName::Plus).size(px(13.)).text_color(
                                        if is_creating { p.accent } else { p.accent_fg },
                                    ),
                                )
                                .child("新增规则"),
                        )
                    })
                    .when(self.active_view == ActiveView::LiveTraffic, |el| {
                        el.child(
                            h_flex()
                                .id("tb-refresh-traffic")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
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
                                    el.child(spinning_icon("tb-lt-spin", px(12.), p.accent))
                                })
                                .when(!self.traffic_loading, |el| {
                                    el.child(
                                        Icon::new(IconName::RefreshCw)
                                            .size(px(12.))
                                            .text_color(p.accent),
                                    )
                                })
                                .child(if self.traffic_loading {
                                    "拉取中…"
                                } else {
                                    "刷新请求"
                                }),
                        )
                    })
                    .when(self.active_view == ActiveView::Subscriptions, |el| {
                        let priv_on = self.subs.privacy_mode;
                        el.child(
                            h_flex()
                                .id("tb-subs-privacy")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(if priv_on {
                                    p.border_strong
                                } else {
                                    p.warning.opacity(0.6)
                                })
                                .bg(if priv_on {
                                    p.surface
                                } else {
                                    p.warning.opacity(0.12)
                                })
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if priv_on { p.fg } else { p.warning })
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(if priv_on {
                                        p.surface_hover
                                    } else {
                                        p.warning.opacity(0.18)
                                    })
                                    .border_color(if priv_on { p.accent } else { p.warning })
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_subscriptions_privacy(cx);
                                }))
                                .child(
                                    Icon::new(if priv_on {
                                        IconName::EyeOff
                                    } else {
                                        IconName::Eye
                                    })
                                    .size(px(12.))
                                    .text_color(if priv_on { p.accent } else { p.warning }),
                                )
                                .child(if priv_on {
                                    "隐私保护"
                                } else {
                                    "链接可见"
                                }),
                        )
                        .child(
                            h_flex()
                                .id("tb-update-ext")
                                .test_support()
                                .h(px(30.))
                                .px_3()
                                .rounded_lg()
                                .bg(p.primary_bg())
                                .text_color(p.accent_fg)
                                .shadow(p.accent_shadows())
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.primary_bg_hover()))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_external_resources(cx);
                                }))
                                .when(self.ext_loading, |el| {
                                    el.child(spinning_icon("tb-ext-spin", px(12.), p.accent_fg))
                                })
                                .when(!self.ext_loading, |el| {
                                    el.child(
                                        Icon::new(IconName::RefreshCw)
                                            .size(px(12.))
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
                        let priv_on = self.backups_panel.privacy_mode;
                        el.child(
                            h_flex()
                                .id("tb-backups-privacy")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(if priv_on {
                                    p.border_strong
                                } else {
                                    p.warning.opacity(0.6)
                                })
                                .bg(if priv_on {
                                    p.surface
                                } else {
                                    p.warning.opacity(0.12)
                                })
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if priv_on { p.fg } else { p.warning })
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(if priv_on {
                                        p.surface_hover
                                    } else {
                                        p.warning.opacity(0.18)
                                    })
                                    .border_color(if priv_on { p.accent } else { p.warning })
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_backups_privacy(cx);
                                }))
                                .child(
                                    Icon::new(if priv_on {
                                        IconName::EyeOff
                                    } else {
                                        IconName::Eye
                                    })
                                    .size(px(12.))
                                    .text_color(if priv_on { p.accent } else { p.warning }),
                                )
                                .child(if priv_on {
                                    "隐私保护"
                                } else {
                                    "明文预览"
                                }),
                        )
                        .child(
                            h_flex()
                                .id("tb-new-backup")
                                .test_support()
                                .h(px(30.))
                                .px_3()
                                .rounded_lg()
                                .bg(p.primary_bg())
                                .text_color(p.accent_fg)
                                .shadow(p.accent_shadows())
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.primary_bg_hover()))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.create_backup_now(cx);
                                }))
                                .child(
                                    Icon::new(IconName::GalleryVerticalEnd)
                                        .size(px(12.))
                                        .text_color(p.accent_fg),
                                )
                                .child("创建快照备份"),
                        )
                    })
                    .when(self.active_view == ActiveView::FinalConfig, |el| {
                        el.child(
                            h_flex()
                                .id("tb-toggle-private")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(p.surface)
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(p.fg_secondary)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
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
                                    .size(px(12.5))
                                    .text_color(p.fg_muted),
                                )
                                .child(if self.show_private_links {
                                    "隐藏私有链接"
                                } else {
                                    "显示私有链接"
                                }),
                        )
                        .child(
                            h_flex()
                                .id("tb-final-import")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(p.surface)
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(p.fg_secondary)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_import_picker(cx);
                                }))
                                .child(
                                    Icon::new(IconName::FolderOpen)
                                        .size(px(12.))
                                        .text_color(p.fg_muted),
                                )
                                .child("导入配置"),
                        )
                        .when(crate::surge::is_mihomo_backend(), |el| {
                            el.child(
                                h_flex()
                                    .id("tb-mihomo-core-btn")
                                    .test_support()
                                    .h(px(30.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border_strong)
                                    .bg(p.surface)
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(p.fg_secondary)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_mihomo_core_modal(window, cx);
                                    }))
                                    .child(
                                        Icon::new(IconName::Inspector)
                                            .size(px(12.))
                                            .text_color(p.fg_muted),
                                    )
                                    .child("mihomo 内核"),
                            )
                        })
                        .when(cfg!(target_os = "windows"), |el| {
                            let has_update = self.app_update_panel.update_info.is_some();
                            let checking = self.app_update_panel.checking;
                            let label = if has_update {
                                format!("更新到 {}", self.app_update_panel.latest_tag)
                            } else if checking {
                                "检查中…".to_string()
                            } else {
                                "检查更新".to_string()
                            };
                            el.child(
                                h_flex()
                                    .id("tb-check-update-btn")
                                    .test_support()
                                    .h(px(30.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if has_update { p.accent } else { p.border_strong })
                                    .bg(if has_update { p.accent_soft } else { p.surface })
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(if has_update {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if has_update { p.accent } else { p.fg_secondary })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_app_update_modal(window, cx);
                                    }))
                                    .when(checking, |el| {
                                        el.child(spinning_icon("tb-update-spin", px(12.), p.accent))
                                    })
                                    .when(!checking, |el| {
                                        el.child(
                                            Icon::new(IconName::RefreshCw)
                                                .size(px(12.))
                                                .text_color(if has_update { p.accent } else { p.fg_muted }),
                                        )
                                    })
                                    .child(label)
                                    .when(has_update, |el| {
                                        el.child(
                                            div()
                                                .w(px(6.))
                                                .h(px(6.))
                                                .rounded_full()
                                                .bg(p.accent),
                                        )
                                    }),
                            )
                        })
                        .child(
                            h_flex()
                                .id("tb-final-export")
                                .test_support()
                                .h(px(30.))
                                .px_2p5()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(p.surface)
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(p.fg_secondary)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_export_modal(cx);
                                }))
                                .child(
                                    Icon::new(IconName::ExternalLink)
                                        .size(px(12.))
                                        .text_color(p.fg_muted),
                                )
                                .child("导出配置"),
                        )
                        .child(
                            h_flex()
                                .id("tb-copy-final")
                                .test_support()
                                .h(px(30.))
                                .px_3()
                                .rounded_lg()
                                .bg(p.primary_bg())
                                .text_color(p.accent_fg)
                                .shadow(p.accent_shadows())
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.primary_bg_hover()))
                                .on_click(cx.listener(|this, _, _, cx| this.copy_final_config(cx)))
                                .child(
                                    Icon::new(IconName::Copy)
                                        .size(px(12.))
                                        .text_color(p.accent_fg),
                                )
                                .child("复制配置"),
                        )
                    })
                    // Subtle Undo icon button
                    .when(undo_len > 0, |el| {
                        el.child(
                            h_flex()
                                .id("tb-undo")
                                .test_support()
                                .h(px(30.))
                                .px_2()
                                .rounded_lg()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(p.surface)
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(p.fg_secondary)
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(p.surface_hover)
                                        .text_color(p.fg)
                                        .border_color(p.accent)
                                })
                                .on_click(cx.listener(|this, _, window, cx| this.undo(window, cx)))
                                .child(Icon::new(IconName::Undo2).size(px(12.5)))
                                .child(format!("{undo_len}")),
                        )
                    })
                    // Collapsible Inspector / Diagnosis Drawer Toggle on Routes & DNS views
                    .when(
                        matches!(self.active_view, ActiveView::Routes | ActiveView::Dns),
                        |el| {
                            let is_open = if self.active_view == ActiveView::Dns {
                                self.dns.drawer_open
                            } else {
                                self.inspector_open
                            };
                            el.child(
                                div()
                                    .id("tb-toggle-inspector")
                                    .test_support()
                                    .w(px(30.))
                                    .h(px(30.))
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if is_open {
                                        p.accent.opacity(0.45)
                                    } else {
                                        p.border_strong
                                    })
                                    .bg(if is_open { p.accent_soft } else { p.surface })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(p.surface_hover).border_color(p.accent.opacity(0.6))
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if this.active_view == ActiveView::Dns {
                                            this.toggle_dns_drawer(cx);
                                        } else {
                                            this.toggle_inspector(window, cx);
                                        }
                                    }))
                                    .child(
                                        Icon::new(if is_open {
                                            IconName::PanelRightClose
                                        } else {
                                            IconName::PanelRightOpen
                                        })
                                        .size(px(14.))
                                        .text_color(
                                            if is_open { p.accent } else { p.fg_secondary },
                                        ),
                                    ),
                            )
                        },
                    ),
            )
    }

    fn toggle_inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inspector_open {
            self.set_inspector_open(false, cx);
        } else {
            self.set_inspector_open(true, cx);
            self.inspector_seq = self.inspector_seq.wrapping_add(1);
            if self.inspector_mode.is_none() {
                if let Some(first) = self.workspace.rules.first().cloned() {
                    self.select_rule_for_inspector(first.id, window, cx);
                    return;
                }
            }
            cx.notify();
        }
    }

    // -------------------------------------------------------------------------
    // Floating Bottom Draft / Publish Bar (Designs 1 & 2!)
    // -------------------------------------------------------------------------
    fn render_floating_draft_bar(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.active_view == ActiveView::Dns && self.dns.has_draft() {
            let count = self.dns.draft_diff_count().max(1);
            let right_inset = if self.dns.drawer_open {
                px(368.)
            } else {
                px(0.)
            };
            return Some(
                div()
                    .id("floating-host-draft-anchor")
                    .absolute()
                    .bottom(px(18.))
                    .left_0()
                    .flex()
                    .justify_center()
                    .px_6()
                    .child(animated_floating_bar(
                        "floating-host-draft-bar",
                        h_flex()
                            .id("floating-host-draft-pill")
                            .test_support()
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .px_4()
                            .py_2p5()
                            .rounded_2xl()
                            .bg(p.floating_bg)
                            .border_1()
                            .border_color(p.floating_border)
                            .shadow(p.floating_shadows())
                            .items_center()
                            .gap_4()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .when(self.busy, |el| {
                                        el.child(spinning_icon("host-pub-spin", px(13.5), p.accent))
                                    })
                                    .when(!self.busy, |el| {
                                        el.child(breathing_dot("host-draft-dot", px(6.5), p.warning))
                                    })
                                    .child(
                                        v_flex()
                                            .gap(px(1.))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child(if self.busy {
                                                        "正在备份并发布 Host 到 Surge…".to_string()
                                                    } else {
                                                        format!("{count} 处本地 Host 草稿待发布")
                                                    }),
                                            )
                                            .when(!self.busy, |el| {
                                                el.child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(p.fg_muted)
                                                        .child(if crate::surge::is_mihomo_backend() {
                                                            "将自动备份原配置并通过 mihomo API 校验重载"
                                                        } else {
                                                            "将自动备份原配置并通过 surge-cli 校验重载"
                                                        }),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .when(!self.busy, |el| {
                                        el.child(
                                            div()
                                                .id("host-draft-discard")
                                                .test_support()
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded_lg()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg_muted)
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(p.danger.opacity(0.10))
                                                        .text_color(p.danger)
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.host_discard_draft(cx);
                                                }))
                                                .child("放弃"),
                                        )
                                        .child(
                                            h_flex()
                                                .id("host-draft-publish")
                                                .test_support()
                                                .px_3p5()
                                                .py_1p5()
                                                .rounded_lg()
                                                .bg(p.primary_bg())
                                                .text_color(p.accent_fg)
                                                .shadow(p.accent_shadows())
                                                .items_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .hover(move |s| s.bg(p.primary_bg_hover()))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.host_publish_draft(cx);
                                                }))
                                                .child("发布 Host")
                                                .child(
                                                    div()
                                                        .px_1()
                                                        .py(px(0.5))
                                                        .rounded(px(4.))
                                                        .bg(hsla(0., 0., 1., 0.18))
                                                        .text_size(px(10.))
                                                        .text_color(p.accent_fg)
                                                        .child("⌘S"),
                                                ),
                                        )
                                    }),
                            ),
                    ))
                    .with_spring(
                        "floating-host-bar-right-spring",
                        SpringAnimation::new(SpringConfig::new(420.0, 34.0, 1.0))
                            .with_epsilon(0.5)
                            .to(right_inset),
                        |el, r| el.right(r),
                    )
                    .into_any_element(),
            );
        }

        let pending = self.pending_changes();
        if pending.is_empty() && !self.busy {
            return None;
        }
        let total = pending.len();
        let mut added = 0usize;
        let mut modified = 0usize;
        let mut removed = 0usize;
        for item in pending {
            match item {
                ChangeItem::Added { .. } => added += 1,
                ChangeItem::Removed { .. } => removed += 1,
                ChangeItem::Modified { .. }
                | ChangeItem::Toggled { .. }
                | ChangeItem::Updated { .. } => modified += 1,
            }
        }
        let mut parts = Vec::new();
        if added > 0 {
            parts.push(format!("+{added} 新增"));
        }
        if modified > 0 {
            parts.push(format!("~{modified} 修改"));
        }
        if removed > 0 {
            parts.push(format!("-{removed} 移除"));
        }
        let breakdown = parts.join(" · ");
        let is_draft_only = self.workspace.is_draft_mode;

        let on_changes_view = self.active_view == ActiveView::ChangesAndBackups;
        let right_inset = if self.active_view == ActiveView::Routes && self.inspector_open {
            px(332.)
        } else {
            px(0.)
        };

        Some(
            div()
                .absolute()
                .bottom(px(18.))
                .left_0()
                .flex()
                .justify_center()
                .px_6()
                .child(animated_floating_bar(
                    SharedString::from(format!("floating-draft-{}", self.floating_bar_seq)),
                    h_flex()
                        .id("floating-draft-bar")
                        .test_support()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .px_3p5()
                        .py_2()
                        .rounded_2xl()
                        .bg(p.floating_bg)
                        .border_1()
                        .border_color(p.floating_border)
                        .shadow(p.floating_shadows())
                        .items_center()
                        .gap_4()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .when(self.busy, |el| {
                                    el.child(spinning_icon("draft-busy-spin", px(14.), p.accent))
                                })
                                .when(!self.busy, |el| {
                                    el.child(breathing_dot("draft-dot", px(6.5), p.warning))
                                })
                                .child(
                                    v_flex()
                                        .gap(px(1.))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child(if self.busy {
                                                    "正在备份并发布到 Surge…".to_string()
                                                } else if is_draft_only {
                                                    format!("{total} 处草稿待保存")
                                                } else {
                                                    format!("{total} 处待发布变更")
                                                }),
                                        )
                                        .when(!breakdown.is_empty() && !self.busy, |el| {
                                            el.child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.fg_muted)
                                                    .child(breakdown),
                                            )
                                        }),
                                ),
                        )
                        .child(h_flex().items_center().gap_1p5().when(!self.busy, |el| {
                            el.when(!on_changes_view, |el| {
                                el.child(
                                    div()
                                        .id("draft-review")
                                        .test_support()
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface_subtle)
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.fg_secondary)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.switch_view(ActiveView::ChangesAndBackups, cx);
                                        }))
                                        .child("查看 Diff"),
                                )
                            })
                            .child(
                                div()
                                    .id("draft-discard")
                                    .test_support()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded_lg()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_muted)
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(p.danger.opacity(0.10)).text_color(p.danger)
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.discard_staged_changes(window, cx);
                                    }))
                                    .child("放弃"),
                            )
                            .child(
                                h_flex()
                                    .id("draft-publish")
                                    .test_support()
                                    .px_3p5()
                                    .py_1p5()
                                    .rounded_lg()
                                    .bg(p.primary_bg())
                                    .text_color(p.accent_fg)
                                    .shadow(p.accent_shadows())
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.primary_bg_hover()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.publish_staged_changes(cx);
                                    }))
                                    .child(if is_draft_only {
                                        "保存草稿"
                                    } else {
                                        "发布变更"
                                    })
                                    .child(
                                        div()
                                            .px_1()
                                            .py(px(0.5))
                                            .rounded(px(4.))
                                            .bg(hsla(0., 0., 1., 0.18))
                                            .text_size(px(10.))
                                            .text_color(p.accent_fg)
                                            .child("⌘S"),
                                    ),
                            )
                        })),
                ))
                .with_spring(
                    "floating-bar-right-spring",
                    SpringAnimation::new(SpringConfig::new(420.0, 34.0, 1.0))
                        .with_epsilon(0.5)
                        .to(right_inset),
                    |el, r| el.right(r),
                )
                .into_any_element(),
        )
    }

    // -------------------------------------------------------------------------
    // Top-Center Toast Notification (Never collides with Search Bar or Inspector)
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
                .top(px(60.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px_6()
                .child(animated_toast(
                    SharedString::from(format!("toast-{}", self.toast_seq)),
                    h_flex()
                        .id("toast-pill")
                        .test_support()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .max_w(px(480.))
                        .px_3p5()
                        .py_2()
                        .rounded_full()
                        .bg(p.floating_bg)
                        .border_1()
                        .border_color(col.opacity(0.38))
                        .shadow(p.floating_shadows())
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toast_visible = false;
                            cx.notify();
                        }))
                        .child(Icon::new(icon).size(px(14.)).text_color(col))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.fg)
                                .truncate()
                                .child(self.status_message.clone()),
                        )
                        .child(
                            Icon::new(IconName::Close)
                                .size(px(11.))
                                .text_color(p.fg_muted),
                        ),
                ))
                .into_any_element(),
        )
    }

    fn render_readonly_banner(&self, p: Palette) -> Option<AnyElement> {
        let err = self.workspace.error.as_ref()?;
        Some(
            h_flex()
                .w_full()
                .flex_shrink_0()
                .px_4()
                .py_2()
                .bg(p.danger.opacity(0.10))
                .border_b_1()
                .border_color(p.danger.opacity(0.24))
                .items_center()
                .gap_2()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size(px(13.))
                        .text_color(p.danger),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.danger)
                        .child(err.clone()),
                )
                .into_any_element(),
        )
    }
}

impl Render for SurgePilotApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let app_update_modal = self.render_app_update_modal(window, p, cx);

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
                if this.app_update_panel.open {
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
