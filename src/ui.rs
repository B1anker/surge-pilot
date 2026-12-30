mod app_update;
mod backups;
mod capture;
mod dns;
mod export;
mod group_source;
mod local_proxy_modal;
mod mihomo_core;
mod routes;
pub mod style;
mod subscriptions;
mod views;
mod chrome;
mod components;
mod sidebar;
mod state;
mod toolbar;

use crate::apps::{app_icon_lookup_keys, discover_installed_apps};
use crate::surge::{
    AppTrafficGroup, BackupEntry, ChangeItem, ExternalResource, OverrideRule, PolicyGroup,
    ProcessTrafficBreakdown, RecentTrafficSnapshot, RuleType, SERVICE_BUNDLES, SurgeWorkspace,
    TrafficStatDb, TrafficWindow, build_rule_hits_index, display_process_name, format_bytes,
    format_rate, normalize_input, rule_has_flag, rule_process_value, set_rule_flag,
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
        SwitchView9,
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
        KeyBinding::new("cmd-9", SwitchView9, Some("SurgePilot")),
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
        KeyBinding::new("ctrl-9", SwitchView9, Some("SurgePilot")),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActiveView {
    Routes,
    LiveTraffic,
    TrafficCapture,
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
    local_proxy_modal: Entity<local_proxy_modal::LocalProxyModal>,
    routes: state::RoutesState,
    diag: state::DiagnosticsState,
    groups: state::GroupsState,
    apps_cache: state::AppsCache,
    traffic: state::TrafficState,
    capture: state::CaptureState,
    workspace: SurgeWorkspace,
    saved: SurgeWorkspace,
    busy: bool,
    active_view: ActiveView,
    view_transition_seq: u64,
    ext_loading: bool,
    external_resources: Vec<ExternalResource>,
    backups: Vec<BackupEntry>,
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
        let local_proxy_modal = cx.new(|cx| local_proxy_modal::LocalProxyModal::new(window, cx));
        let sub_local_proxy = cx.subscribe(
            &local_proxy_modal,
            |app: &mut SurgePilotApp, _, ev: &local_proxy_modal::LocalProxyEvent, cx| match ev {
                local_proxy_modal::LocalProxyEvent::Save { old_name, edit } => {
                    app.apply_save_local_proxy(old_name.clone(), edit.clone(), cx);
                }
                local_proxy_modal::LocalProxyEvent::Delete { name } => {
                    app.apply_delete_local_proxy(name.clone(), cx);
                }
                local_proxy_modal::LocalProxyEvent::Closed => {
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
        let capture_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入网址自动用浏览器打开（如 https://figma.com），或留空直接录当前浏览器")
        });
        let capture_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选主域或子域…"));
        let capture_note_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("备注（如：来自捕获: figma.com）"));
        let capture_exit_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索订阅名或策略组…"));
        let capture_custom_group_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入新建策略组名"));
        let capture_app_picker_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索本机 App 或进程名…"));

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
                this.routes.editing_rule_id = None;
                let text = this.routes.search_input.read(cx).value();
                let t = text.trim();
                if !t.is_empty() {
                    let looks_like_path = t.starts_with('/')
                        || t.ends_with(".app/")
                        || t.contains('\\')
                        || t.to_ascii_lowercase().ends_with(".exe");
                    if looks_like_path
                        || (!t.contains('.') && t.chars().next().is_some_and(|c| c.is_uppercase()))
                    {
                        this.routes.new_rule_type = RuleType::ProcessName;
                    } else if t.contains('.')
                        && !t.chars().any(char::is_whitespace)
                        && this.routes.new_rule_type == RuleType::ProcessName
                        && !this.apps_cache.installed.iter().any(|app| {
                            app.executable.eq_ignore_ascii_case(t)
                                || app.bundle_path.eq_ignore_ascii_case(t)
                        })
                    {
                        this.routes.new_rule_type = RuleType::DomainSuffix;
                    }
                }
                if !this.routes.new_rule_type.is_app() && this.routes.new_rule_type != RuleType::DomainKeyword {
                    let host = normalize_input(t, RuleType::Domain);
                    if let Some(rule) = this.workspace.rules.iter().find(|r| {
                        matches!(r.rule_type, RuleType::Domain | RuleType::DomainSuffix)
                            && r.value.eq_ignore_ascii_case(&host)
                    }) {
                        this.routes.new_rule_type = rule.rule_type;
                    } else if t.is_empty() {
                        this.routes.new_rule_type = RuleType::DomainSuffix;
                    }
                }
                if this.routes.new_rule_type == RuleType::ProcessName {
                    this.ensure_apps_scanned(cx);
                    this.diag.loading_query = None;
                } else {
                    let q = t.to_string();
                    this.schedule_live_explain(&q, cx);
                }
                cx.notify();
            }
            if matches!(ev, InputEvent::PressEnter { .. }) && !this.routes.new_rule_type.is_app() {
                let query = this.routes.search_input.read(cx).value().to_string();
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
                    this.routes.composer_error = None;
                    let text = this.routes.composer_value_input.read(cx).value();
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
                    this.routes.edit_error = None;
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
                    this.routes.edit_error = None;
                    cx.notify();
                }
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.save_rule_edit(cx);
                }
            },
        );

        let sub_cap_url = cx.subscribe_in(
            &capture_url_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.start_traffic_capture(false, window, cx);
                }
            },
        );
        let sub_cap_search = cx.subscribe_in(
            &capture_search_input,
            window,
            |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        let sub_cap_note = cx.subscribe_in(
            &capture_note_input,
            window,
            |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        let sub_cap_exit_search = cx.subscribe_in(
            &capture_exit_search_input,
            window,
            |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        let sub_cap_custom_grp = cx.subscribe_in(
            &capture_custom_group_input,
            window,
            |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        let sub_cap_app_search = cx.subscribe_in(
            &capture_app_picker_search,
            window,
            |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        );

        let initial_sub_opts = crate::surge::capture::build_subscription_exit_options(
            &external_resources,
            &workspace.groups,
            true,
        );
        let (default_cap_exit, default_cap_tab) = if let Some(first_sub) = initial_sub_opts.first()
        {
            let initial_name = first_sub
                .existing_group
                .clone()
                .unwrap_or_else(|| first_sub.suggested_group_name.clone());
            capture_custom_group_input
                .update(cx, |inp, cx| inp.set_value(initial_name, window, cx));
            (
                state::CaptureExitSelection::Subscription {
                    resource_id: first_sub.resource_id.clone(),
                    pinned_node: None,
                },
                state::ExitPickerTab::Subscription,
            )
        } else {
            (
                state::CaptureExitSelection::Group(default_group.clone()),
                state::ExitPickerTab::Group,
            )
        };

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
            local_proxy_modal,
            routes: state::RoutesState {
                search_input,
                new_rule_type: RuleType::DomainSuffix,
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
            },
            diag: state::DiagnosticsState::new(diag_input),
            groups: state::GroupsState::default(),
            apps_cache: state::AppsCache::default(),
            traffic: state::TrafficState {
                loading: false,
                zoom_start: 0.0,
                zoom_end: 1.0,
                zoom_drag: None,
                zoom_bounds: Rc::new(Cell::new(Bounds::default())),
                preset_override: None,
                expanded_apps: HashMap::new(),
                expand_seq: 1,
                auto_refresh: true,
                poll_seq: 0,
                recent_window: live_recent_window,
                recent_req_count: live_recent_req_count,
                summary: traffic_summary,
                stat_db: traffic_stat_db,
                process_breakdown,
                hourly: hourly_traffic,
                dns_latency,
                rule_usage,
                telemetry_seq: 1,
                live: live_traffic,
                host_explains: HashMap::new(),
                host_explains_inflight: HashSet::new(),
                host_explain_epoch: 0,
            },
            capture: state::CaptureState::new(
                capture_url_input,
                capture_search_input,
                capture_note_input,
                capture_exit_search_input,
                capture_custom_group_input,
                capture_app_picker_search,
                default_cap_exit,
                default_cap_tab,
            ),
            saved: workspace.clone(),
            busy: false,
            workspace,
            active_view: if std::env::args().any(|s| s == "--hosts") {
                ActiveView::Dns
            } else if std::env::args().any(|s| s == "--capture") {
                ActiveView::TrafficCapture
            } else if std::env::args().any(|s| s == "--subscriptions") {
                ActiveView::Subscriptions
            } else if std::env::args().any(|s| s == "--backups") {
                ActiveView::ChangesAndBackups
            } else {
                ActiveView::Routes
            },
            view_transition_seq: 1,
            ext_loading: false,
            external_resources,
            backups,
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
                sub_local_proxy,
                sub_cap_url,
                sub_cap_search,
                sub_cap_note,
                sub_cap_exit_search,
                sub_cap_custom_grp,
                sub_cap_app_search,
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
        self.routes.cached_pending_changes = self.workspace.compute_changes_against(&self.saved.rules);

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
        self.routes.cached_dirty_ids = dirty_ids;

        let hits_idx = build_rule_hits_index(&self.traffic.rule_usage);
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
        self.routes.cached_rule_hits = rule_hits;
        self.routes.cached_total_personal_hits = total_hits;
        self.routes.cached_max_personal_hits = max_hits;

        let mut rule_icons = HashMap::new();
        if !self.apps_cache.icons.is_empty() {
            for r in &self.workspace.rules {
                if r.rule_type.is_app() {
                    if let Some(icon) = self.resolve_app_icon(&r.value) {
                        rule_icons.insert(r.id, icon);
                    }
                }
            }
        }
        self.routes.cached_rule_icons = rule_icons;
    }

    pub(super) fn pending_changes(&self) -> &[ChangeItem] {
        &self.routes.cached_pending_changes
    }

    pub(super) fn set_inspector_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if open {
            if !self.routes.inspector_mounted {
                self.routes.inspector_slide_from_edge = true;
                self.routes.inspector_mounted = true;
            }
            self.routes.inspector_open = true;
            self.routes.inspector_unmount_seq = self.routes.inspector_unmount_seq.wrapping_add(1);
            cx.notify();
        } else {
            self.routes.inspector_open = false;
            self.routes.inspector_unmount_seq = self.routes.inspector_unmount_seq.wrapping_add(1);
            let seq = self.routes.inspector_unmount_seq;
            cx.notify();
            let timer = cx.background_executor().timer(Duration::from_millis(320));
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |app, cx| {
                    if !app.routes.inspector_open && app.routes.inspector_unmount_seq == seq {
                        app.routes.inspector_mounted = false;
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
            self.traffic.poll_seq = self.traffic.poll_seq.wrapping_add(1);
            if view == ActiveView::LiveTraffic {
                self.refresh_live_traffic_with_mode(true, cx);
                if self.traffic.auto_refresh {
                    self.start_live_traffic_poller(cx);
                }
            } else if view == ActiveView::Dns {
                if self.traffic.dns_latency.is_none() {
                    self.refresh_dns_latency(cx);
                }
                self.ensure_dns_initial_diagnosis(cx);
            } else if view == ActiveView::Groups {
                self.ensure_subscription_proxies_loaded(false, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn ensure_subscription_proxies_loaded(
        &mut self,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        if !force
            && (self.groups.subscription_proxies_loaded || self.groups.subscription_proxies_loading)
        {
            return;
        }
        self.groups.subscription_proxies_loading = true;
        let local_names: Vec<String> = self
            .workspace
            .local_proxy_nodes()
            .into_iter()
            .map(|n| n.name)
            .collect();
        let task = cx
            .background_executor()
            .spawn(async move { crate::surge::proxies::fetch_subscription_proxies(&local_names) });
        cx.spawn(async move |this, cx| {
            let items = task.await;
            let _ = this.update(cx, |app, cx| {
                app.groups.subscription_proxies = items;
                app.groups.subscription_proxies_loaded = true;
                app.groups.subscription_proxies_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn apply_traffic_preset(&mut self, w: TrafficWindow, cx: &mut Context<Self>) {
        let n = self
            .traffic.hourly
            .as_ref()
            .map(|h| h.hours.len())
            .unwrap_or(0);
        let denom = n.saturating_sub(1).max(1) as f32;
        match w {
            TrafficWindow::Today => {
                self.traffic.zoom_start = 0.0;
                self.traffic.zoom_end = 1.0;
                self.traffic.preset_override = None;
            }
            TrafficWindow::ThisMonth => {
                self.traffic.zoom_start = 0.0;
                self.traffic.zoom_end = 1.0;
                self.traffic.preset_override = Some(TrafficWindow::ThisMonth);
            }
            TrafficWindow::H12 => {
                self.traffic.zoom_end = 1.0;
                self.traffic.zoom_start = if n > 12 { (n - 12) as f32 / denom } else { 0.0 };
                self.traffic.preset_override = Some(TrafficWindow::H12);
            }
            TrafficWindow::H6 => {
                self.traffic.zoom_end = 1.0;
                self.traffic.zoom_start = if n > 6 { (n - 6) as f32 / denom } else { 0.0 };
                self.traffic.preset_override = Some(TrafficWindow::H6);
            }
            TrafficWindow::M60 => {
                self.traffic.zoom_end = 1.0;
                self.traffic.zoom_start = if n > 2 { (n - 2) as f32 / denom } else { 0.0 };
                self.traffic.preset_override = Some(TrafficWindow::M60);
            }
            TrafficWindow::M5 | TrafficWindow::M15 | TrafficWindow::H24 => {
                self.traffic.zoom_end = 1.0;
                self.traffic.zoom_start = if matches!(w, TrafficWindow::H24) {
                    0.0
                } else if n > 2 {
                    (n - 2) as f32 / denom
                } else {
                    0.0
                };
                self.traffic.preset_override = Some(w);
            }
        }
        cx.notify();
    }

    pub(super) fn reset_traffic_zoom(&mut self, cx: &mut Context<Self>) {
        self.traffic.zoom_start = 0.0;
        self.traffic.zoom_end = 1.0;
        self.traffic.preset_override = None;
        cx.notify();
    }

    pub(super) fn toggle_traffic_app_expand(
        &mut self,
        key: String,
        hosts: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if self.traffic.expanded_apps.remove(&key).is_none() {
            self.traffic.expand_seq = self.traffic.expand_seq.wrapping_add(1);
            self.traffic
                .expanded_apps
                .insert(key, self.traffic.expand_seq);
            self.explain_traffic_hosts(hosts, cx);
        }
        cx.notify();
    }

    pub(super) fn explain_traffic_hosts(&mut self, hosts: Vec<String>, cx: &mut Context<Self>) {
        if !self.surge_cli_ready {
            return;
        }
        let mut pending = Vec::new();
        for raw in hosts {
            let clean = normalize_input(&raw, RuleType::DomainSuffix).to_lowercase();
            if clean.is_empty()
                || !clean.contains('.')
                || self.traffic.host_explains.contains_key(&clean)
                || self.traffic.host_explains_inflight.contains(&clean)
            {
                continue;
            }
            self.traffic.host_explains_inflight.insert(clean.clone());
            pending.push(clean);
        }
        if pending.is_empty() {
            return;
        }
        let epoch = self.traffic.host_explain_epoch;
        let routing = Self::services(cx).routing;
        let task = cx.background_executor().spawn(async move {
            let mut results = Vec::with_capacity(pending.len());
            for host in pending {
                let res = routing.explain_domain(&host);
                results.push((host, res));
            }
            results
        });
        cx.spawn(async move |this, cx| {
            let results = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.traffic.host_explain_epoch != epoch {
                    return;
                }
                for (host, res) in results {
                    app.traffic.host_explains_inflight.remove(&host);
                    if let Ok(info) = res {
                        app.traffic.host_explains.insert(host, info);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn invalidate_traffic_host_explains(&mut self) {
        self.traffic.host_explain_epoch = self.traffic.host_explain_epoch.wrapping_add(1);
        self.traffic.host_explains.clear();
        self.traffic.host_explains_inflight.clear();
    }

    pub(super) fn explain_expanded_traffic_hosts(&mut self, cx: &mut Context<Self>) {
        if self.traffic.expanded_apps.is_empty() {
            return;
        }
        let mut hosts = Vec::new();
        for g in &self.traffic.live {
            if self.traffic.expanded_apps.contains_key(&g.process) {
                hosts.extend(g.hosts.iter().map(|h| h.host.clone()));
            }
        }
        for g in self
            .traffic
            .process_breakdown
            .today
            .iter()
            .chain(self.traffic.process_breakdown.month.iter())
        {
            if self.traffic.expanded_apps.contains_key(&g.process) {
                hosts.extend(g.hosts.iter().map(|h| h.host.clone()));
            }
        }
        self.explain_traffic_hosts(hosts, cx);
    }

    pub(super) fn toggle_live_auto_refresh(&mut self, cx: &mut Context<Self>) {
        self.traffic.auto_refresh = !self.traffic.auto_refresh;
        self.traffic.poll_seq = self.traffic.poll_seq.wrapping_add(1);
        if self.traffic.auto_refresh && self.active_view == ActiveView::LiveTraffic {
            self.refresh_live_traffic_with_mode(true, cx);
            self.start_live_traffic_poller(cx);
        }
        cx.notify();
    }

    fn start_live_traffic_poller(&mut self, cx: &mut Context<Self>) {
        self.traffic.poll_seq = self.traffic.poll_seq.wrapping_add(1);
        let seq = self.traffic.poll_seq;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.active_view != ActiveView::LiveTraffic
                            || !app.traffic.auto_refresh
                            || app.traffic.poll_seq != seq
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
        self.routes.highlight_seq = self.routes.highlight_seq.wrapping_add(1);
        let seq = self.routes.highlight_seq;
        self.routes.highlighted_rule_value = Some(value);
        let timer = cx.background_executor().timer(Duration::from_millis(2600));
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |app, cx| {
                if app.routes.highlight_seq == seq {
                    app.routes.highlighted_rule_value = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn sync_floating_bar_state(&mut self) {
        self.rebuild_render_caches();
        let has_pending = !self.routes.cached_pending_changes.is_empty();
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
            !self.routes.inspector_open || self.routes.inspector_mode != Some(InspectorMode::EditRule(rule.id));
        self.set_inspector_open(true, cx);
        self.routes.inspector_mode = Some(InspectorMode::EditRule(rule.id));
        if changed {
            self.routes.inspector_seq = self.routes.inspector_seq.wrapping_add(1);
        }
        self.routes.editing_rule_id = None;
        self.routes.inspector_app_picker_open = false;
        self.routes.edit_type = rule.rule_type;
        self.routes.edit_group = rule.group.clone();
        self.routes.edit_flags = rule.extra_flags.clone();
        self.routes.edit_error = None;
        self.routes.edit_value_input
            .update(cx, |inp, cx| inp.set_value(rule.value.clone(), window, cx));
        self.routes.edit_note_input
            .update(cx, |inp, cx| inp.set_value(rule.note.clone(), window, cx));
        if rule.rule_type == RuleType::ProcessName {
            self.ensure_apps_scanned(cx);
        }
        cx.notify();
    }

    fn resync_selected_rule_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(InspectorMode::EditRule(rid)) = self.routes.inspector_mode {
            if let Some(rule) = self.workspace.rules.iter().find(|r| r.id == rid).cloned() {
                self.routes.edit_type = rule.rule_type;
                self.routes.edit_group = rule.group.clone();
                self.routes.edit_flags = rule.extra_flags.clone();
                self.routes.edit_error = None;
                self.routes.edit_value_input
                    .update(cx, |inp, cx| inp.set_value(rule.value, window, cx));
                self.routes.edit_note_input
                    .update(cx, |inp, cx| inp.set_value(rule.note, window, cx));
            } else if let Some(first) = self.workspace.rules.first().cloned() {
                self.select_rule_for_inspector(first.id, window, cx);
            } else {
                self.routes.inspector_mode = None;
            }
        }
    }

    pub(super) fn open_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_view = ActiveView::Routes;
        self.set_inspector_open(true, cx);
        self.routes.inspector_mode = Some(InspectorMode::CreateRule);
        self.routes.inspector_seq = self.routes.inspector_seq.wrapping_add(1);
        self.routes.composer_error = None;
        self.routes.bundles_open = false;
        self.routes.selected_bundle_id = None;
        self.routes.inspector_app_picker_open = self.routes.composer_type == RuleType::ProcessName;
        if self.routes.composer_type == RuleType::ProcessName {
            self.ensure_apps_scanned(cx);
        }
        let handle = self.routes.composer_value_input.read(cx).focus_handle(cx);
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
        self.routes.inspector_mode = Some(InspectorMode::CreateRule);
        self.routes.inspector_seq = self.routes.inspector_seq.wrapping_add(1);
        self.routes.composer_error = None;
        self.routes.bundles_open = false;
        self.routes.selected_bundle_id = None;
        self.set_composer_type(rt, cx);
        self.routes.composer_value_input
            .update(cx, |inp, cx| inp.set_value(value, window, cx));
        let handle = self.routes.composer_value_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    pub(super) fn set_composer_type(&mut self, rt: RuleType, cx: &mut Context<Self>) {
        if self.routes.composer_type != rt {
            self.routes.composer_type = rt;
            self.routes.composer_flags = match rt {
                RuleType::DomainSuffix | RuleType::DomainKeyword => "extended-matching".to_string(),
                RuleType::Domain | RuleType::ProcessName => String::new(),
            };
        }
        if rt == RuleType::ProcessName {
            self.ensure_apps_scanned(cx);
            self.routes.inspector_app_picker_open = true;
        } else {
            self.routes.inspector_app_picker_open = false;
        }
        self.routes.composer_error = None;
        cx.notify();
    }

    pub(super) fn submit_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw_val = self.routes.composer_value_input.read(cx).value().to_string();
        let note = self.routes.composer_note_input.read(cx).value().to_string();
        let mut flags = self.routes.composer_flags.clone();
        if self.routes.composer_type.is_app() {
            flags = set_rule_flag(&flags, "extended-matching", false);
        } else {
            flags = set_rule_flag(&flags, "include-children", false);
        }
        match self.workspace.upsert_rule_with_options(
            &raw_val,
            self.routes.composer_type,
            &self.routes.composer_group,
            &flags,
            &note,
        ) {
            Ok(clean) => {
                self.routes.composer_error = None;
                self.routes.filter_group_id = None;
                self.routes.kind_filter = RuleKindFilter::All;
                self.routes.composer_value_input
                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                self.routes.composer_note_input
                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                self.flash_highlight(clean.clone(), cx);
                if let Some(created) = self
                    .workspace
                    .rules
                    .iter()
                    .find(|r| {
                        r.rule_type == self.routes.composer_type && r.value.eq_ignore_ascii_case(&clean)
                    })
                    .cloned()
                {
                    self.select_rule_for_inspector(created.id, window, cx);
                }
                let label = self.workspace.group_label(&self.routes.composer_group);
                self.stage_change(format!("新增 {clean} →「{label}」"), cx);
            }
            Err(e) => {
                self.routes.composer_error = Some(e);
                cx.notify();
            }
        }
    }

    pub(super) fn save_rule_edit(&mut self, cx: &mut Context<Self>) {
        let Some(InspectorMode::EditRule(rule_id)) = self.routes.inspector_mode else {
            return;
        };
        let value = self.routes.edit_value_input.read(cx).value().to_string();
        let note = self.routes.edit_note_input.read(cx).value().to_string();
        let mut flags = self.routes.edit_flags.clone();
        if self.routes.edit_type.is_app() {
            flags = set_rule_flag(&flags, "extended-matching", false);
        } else {
            flags = set_rule_flag(&flags, "include-children", false);
        }
        match self.workspace.update_rule(
            rule_id,
            self.routes.edit_type,
            &value,
            &self.routes.edit_group,
            &flags,
            &note,
        ) {
            Ok(clean) => {
                self.routes.edit_error = None;
                self.flash_highlight(clean.clone(), cx);
                self.stage_change(format!("更新规则 {clean}"), cx);
            }
            Err(e) => {
                self.routes.edit_error = Some(e);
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
        self.routes.editing_rule_id = None;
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
                        app.invalidate_traffic_host_explains();
                        app.explain_expanded_traffic_hosts(cx);
                        app.sync_floating_bar_state();
                        let detail = routes
                            .first()
                            .map(|r| format!(" · {} → {}", r.query, r.final_node))
                            .unwrap_or_else(|| " · 配置已读回校验".into());
                        if !routes.is_empty() {
                            app.diag.history = routes;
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
        self.diag.seq = self.diag.seq.wrapping_add(1);
        let seq = self.diag.seq;
        if !self.surge_cli_ready || self.routes.new_rule_type.is_app() {
            self.diag.loading_query = None;
            return;
        }
        let clean = normalize_input(raw, RuleType::DomainSuffix);
        if clean.is_empty() || !clean.contains('.') {
            self.diag.loading_query = None;
            return;
        }
        if self
            .diag.history
            .iter()
            .any(|r| r.query.eq_ignore_ascii_case(&clean))
        {
            self.diag.loading_query = None;
            return;
        }
        self.diag.loading_query = Some(clean.clone());
        let routing = Self::services(cx).routing;
        let timer = cx.background_executor().timer(Duration::from_millis(320));
        cx.spawn(async move |this, cx| {
            timer.await;
            let should_run = this
                .update(cx, |app, _| app.diag.seq == seq)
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
                if app.diag.seq != seq {
                    return;
                }
                app.diag.loading_query = None;
                if let Ok(info) = res {
                    app.diag.history
                        .retain(|d| !d.query.eq_ignore_ascii_case(&info.query));
                    app.diag.history.insert(0, info);
                    app.diag.history.truncate(16);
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
        if self.traffic.loading {
            return;
        }
        self.traffic.loading = true;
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
                app.traffic.loading = false;
                app.traffic.recent_window = snapshot.time_span_label();
                app.traffic.recent_req_count = snapshot.request_count;
                app.traffic.live = snapshot.groups;
                app.traffic.summary = summary;
                if !stat_db.is_empty() {
                    app.traffic.stat_db = stat_db;
                }
                if !breakdown.today.is_empty() || !breakdown.month.is_empty() {
                    app.traffic.process_breakdown = breakdown;
                }
                if hourly.is_some() {
                    app.traffic.hourly = hourly;
                }
                if !usage.is_empty() {
                    app.traffic.rule_usage = usage;
                    app.rebuild_render_caches();
                }
                app.explain_expanded_traffic_hosts(cx);
                if silent {
                    cx.notify();
                } else {
                    app.traffic.telemetry_seq = app.traffic.telemetry_seq.wrapping_add(1);
                    let w = app.traffic.preset_override.unwrap_or(TrafficWindow::Today);
                    let total_b = app.traffic.stat_db.global_pair(w).total();
                    let (_, count, _) = app.traffic.stat_db.top_processes(w, 24);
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
                    app.traffic.dns_latency = report;
                    app.traffic.telemetry_seq = app.traffic.telemetry_seq.wrapping_add(1);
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
        if self.groups.testing_id.is_some() {
            return;
        }
        self.groups.testing_id = Some(group_id.clone());
        cx.notify();
        let gid = group_id.clone();
        let routing = Self::services(cx).routing;
        let task = cx
            .background_executor()
            .spawn(async move { routing.test_group_latency(&gid) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                app.groups.testing_id = None;
                match res {
                    Ok(info) => {
                        app.groups.latency_results
                            .insert(group_id.clone(), info.clone());
                        app.set_status(format!("策略组「{group_id}」测速完成：{info}"), false, cx);
                    }
                    Err(e) => {
                        app.groups.latency_results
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
        self.diag.seq = self.diag.seq.wrapping_add(1);
        let seq = self.diag.seq;
        self.diag.loading_query = Some(clean.clone());
        cx.notify();
        let q = clean.clone();
        let routing = Self::services(cx).routing;
        let task = cx
            .background_executor()
            .spawn(async move { routing.explain_domain(&q) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.diag.seq == seq {
                    app.diag.loading_query = None;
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
                        app.diag.history
                            .retain(|d| !d.query.eq_ignore_ascii_case(&info.query));
                        app.diag.history.insert(0, info);
                        app.diag.history.truncate(16);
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
        let q = self.diag.input.read(cx).value().trim().to_string();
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
        self.routes.editing_rule_id = None;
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
        let raw = self.routes.search_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            return;
        }
        let rt = self.routes.new_rule_type;
        let clean = self.workspace.upsert_rule(&raw, rt, &group_id, "");
        if clean.is_empty() {
            return;
        }
        self.routes.filter_group_id = None;
        self.routes.kind_filter = RuleKindFilter::All;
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
            self.routes.selected_bundle_id = None;
            self.routes.bundles_open = false;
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
            self.routes.editing_rule_id = None;
            self.flash_highlight(val.clone(), cx);
            if self.routes.inspector_mode == Some(InspectorMode::EditRule(rule_id)) {
                self.routes.edit_group = group_id.clone();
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
            if self.routes.editing_rule_id == Some(rule_id) {
                self.routes.editing_rule_id = None;
            }
            if self.routes.inspector_mode == Some(InspectorMode::EditRule(rule_id)) {
                if let Some(next_rule) = self.workspace.rules.first().cloned() {
                    self.select_rule_for_inspector(next_rule.id, window, cx);
                } else {
                    self.routes.inspector_mode = None;
                }
            }
            self.stage_change(format!("移除 {val}"), cx);
        }
    }

    fn index_app_icons(&mut self) {
        let mut map = HashMap::new();
        for app in &self.apps_cache.installed {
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
        self.apps_cache.icons = map;
        self.rebuild_render_caches();
    }

    pub(super) fn resolve_app_icon(&self, raw: &str) -> Option<Arc<Image>> {
        for key in app_icon_lookup_keys(raw) {
            if let Some(img) = self.apps_cache.icons.get(&key) {
                return Some(img.clone());
            }
        }
        None
    }

    pub(super) fn ensure_apps_scanned(&mut self, cx: &mut Context<Self>) {
        if self.apps_cache.loaded || self.apps_cache.scanning {
            return;
        }
        self.apps_cache.scanning = true;
        let task = cx
            .background_executor()
            .spawn(async move { discover_installed_apps() });
        cx.spawn(async move |this, cx| {
            let apps = task.await;
            let _ = this.update(cx, |app, cx| {
                app.apps_cache.installed = apps;
                app.index_app_icons();
                app.apps_cache.loaded = true;
                app.apps_cache.scanning = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn rescan_apps(&mut self, cx: &mut Context<Self>) {
        if self.apps_cache.scanning {
            return;
        }
        self.apps_cache.scanning = true;
        self.apps_cache.loaded = false;
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { discover_installed_apps() });
        cx.spawn(async move |this, cx| {
            let apps = task.await;
            let _ = this.update(cx, |app, cx| {
                app.apps_cache.installed = apps;
                app.index_app_icons();
                app.apps_cache.loaded = true;
                app.apps_cache.scanning = false;
                app.set_status(
                    format!(
                        "已扫描 {} 个本机 App（加载 {} 个图标）",
                        app.apps_cache.installed.len(),
                        app.apps_cache.installed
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
            ActiveView::TrafficCapture => self.render_capture_view(cx).into_any_element(),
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
        let local_proxy_modal = self
            .local_proxy_modal
            .read(cx)
            .is_open()
            .then(|| self.local_proxy_modal.clone().into_any_element());

        h_flex()
            .key_context("SurgePilot")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                if this.active_view == ActiveView::Dns {
                    let h = this.dns.query.read(cx).focus_handle(cx);
                    window.focus(&h, cx);
                } else if this.active_view == ActiveView::TrafficCapture {
                    let h = if this.capture.phase == state::CapturePhase::Done {
                        this.capture.search_input.read(cx).focus_handle(cx)
                    } else {
                        this.capture.url_input.read(cx).focus_handle(cx)
                    };
                    window.focus(&h, cx);
                } else if this.active_view == ActiveView::Subscriptions {
                    let h = this.subs.query.read(cx).focus_handle(cx);
                    window.focus(&h, cx);
                } else if this.active_view == ActiveView::ChangesAndBackups {
                    let h = this.backups_panel.query.read(cx).focus_handle(cx);
                    window.focus(&h, cx);
                } else {
                    this.switch_view(ActiveView::Routes, cx);
                    let h = this.routes.search_input.read(cx).focus_handle(cx);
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
                if this.local_proxy_modal.read(cx).is_open() {
                    this.close_local_proxy_modal(cx);
                    return;
                }
                if this.groups.source_modal.is_some() {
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
                if this.active_view == ActiveView::TrafficCapture
                    && (this.capture.exit_popover_open
                        || this.capture.preview_open
                        || this.capture.browser_menu_open
                        || this.capture.app_picker_open)
                {
                    this.capture.exit_popover_open = false;
                    this.capture.preview_open = false;
                    this.capture.browser_menu_open = false;
                    this.capture.app_picker_open = false;
                    cx.notify();
                    return;
                }
                if this.routes.bundles_open {
                    this.routes.bundles_open = false;
                    this.routes.selected_bundle_id = None;
                } else if this.routes.editing_rule_id.is_some() {
                    this.routes.editing_rule_id = None;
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
                } else if this.routes.inspector_open {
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
                this.switch_view(ActiveView::TrafficCapture, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView4, _, cx| {
                this.switch_view(ActiveView::Dns, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView5, _, cx| {
                this.switch_view(ActiveView::Groups, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView6, _, cx| {
                this.switch_view(ActiveView::Diagnostics, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView7, _, cx| {
                this.switch_view(ActiveView::Subscriptions, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView8, _, cx| {
                this.switch_view(ActiveView::ChangesAndBackups, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchView9, _, cx| {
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
            .children(local_proxy_modal)
            .children(app_update_modal)
    }
}
