//! Cohesive per-domain UI state structs extracted from `SurgePilotApp`.
//!
//! Grouping state by domain eliminates ~65 flat fields on the root shell and
//! provides a clean stepping stone toward independent GPUI `Entity<T>` views.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::InputState;
use gpui_kit::*;

use super::{InspectorMode, RuleKindFilter, ZoomDragState};
use crate::apps::InstalledApp;
use crate::surge::capture::{
    BrowserFilter, CaptureMode, CaptureSummary, CapturedRequest,
};
use crate::surge::{
    AppTrafficGroup, ChangeItem, DnsLatencyReport, HourlyTrafficReport, ProcessTrafficBreakdown,
    RouteExplain, RuleType, RuleUsageStat, TrafficStatDb, TrafficSummary, TrafficWindow,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CapturePhase {
    Idle,
    Recording,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CaptureFilter {
    All,
    Direct,
    Final,
    Override,
    Selected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AppRouteScope {
    WholeApp,
    DomainsOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WinProcessMatch {
    Name,
    Path,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExitPickerTab {
    Subscription,
    Group,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CaptureExitSelection {
    Subscription {
        resource_id: String,
        pinned_node: Option<String>,
    },
    Group(String),
}

pub(super) struct CaptureState {
    pub mode: CaptureMode,
    pub phase: CapturePhase,
    pub is_appending: bool,
    pub url_input: Entity<InputState>,
    pub search_input: Entity<InputState>,
    pub note_input: Entity<InputState>,
    pub exit_search_input: Entity<InputState>,
    pub custom_group_input: Entity<InputState>,
    pub app_picker_search: Entity<InputState>,
    pub browser_filter: BrowserFilter,
    pub browser_menu_open: bool,
    pub target_app_key: Option<String>,
    pub target_app_label: String,
    pub app_picker_open: bool,
    // Recording runtime state (persists across view navigation!)
    pub poll_seq: u64,
    pub started_at: Option<std::time::Instant>,
    pub elapsed_secs: u64,
    pub last_duration_secs: u64,
    pub watermark_id: u64,
    pub baseline_roots: HashSet<String>,
    pub raw_requests: HashMap<String, CapturedRequest>,
    pub live_feed: Vec<CapturedRequest>,
    pub filtered_noise_live: usize,
    // Summarized results state
    pub summary: CaptureSummary,
    pub selected_app_key: Option<String>,
    pub app_route_scope: AppRouteScope,
    pub app_include_children: bool,
    pub win_process_match: WinProcessMatch,
    pub filter: CaptureFilter,
    pub noise_expanded: bool,
    pub batch_extended_matching: bool,
    // Exit picker & preview dock state
    pub exit_tab: ExitPickerTab,
    pub exit_selection: CaptureExitSelection,
    pub exit_node_drawer_open: bool,
    pub exit_popover_open: bool,
    pub preview_open: bool,
    pub applying: bool,
    pub last_error: Option<String>,
}

impl CaptureState {
    pub fn new(
        url_input: Entity<InputState>,
        search_input: Entity<InputState>,
        note_input: Entity<InputState>,
        exit_search_input: Entity<InputState>,
        custom_group_input: Entity<InputState>,
        app_picker_search: Entity<InputState>,
        default_exit: CaptureExitSelection,
        default_tab: ExitPickerTab,
    ) -> Self {
        Self {
            mode: CaptureMode::Web,
            phase: CapturePhase::Idle,
            is_appending: false,
            url_input,
            search_input,
            note_input,
            exit_search_input,
            custom_group_input,
            app_picker_search,
            browser_filter: BrowserFilter::Auto,
            browser_menu_open: false,
            target_app_key: None,
            target_app_label: "全部活跃 App（录完再选）".to_string(),
            app_picker_open: false,
            poll_seq: 0,
            started_at: None,
            elapsed_secs: 0,
            last_duration_secs: 0,
            watermark_id: 0,
            baseline_roots: HashSet::new(),
            raw_requests: HashMap::new(),
            live_feed: Vec::new(),
            filtered_noise_live: 0,
            summary: CaptureSummary::default(),
            selected_app_key: None,
            app_route_scope: AppRouteScope::WholeApp,
            app_include_children: true,
            win_process_match: WinProcessMatch::Name,
            filter: CaptureFilter::All,
            noise_expanded: false,
            batch_extended_matching: false,
            exit_tab: default_tab,
            exit_selection: default_exit,
            exit_node_drawer_open: false,
            exit_popover_open: false,
            preview_open: false,
            applying: false,
            last_error: None,
        }
    }
}

pub(super) struct DiagnosticsState {
    pub input: Entity<InputState>,
    pub seq: u64,
    pub loading_query: Option<String>,
    pub history: Vec<RouteExplain>,
}

impl DiagnosticsState {
    pub fn new(input: Entity<InputState>) -> Self {
        Self {
            input,
            seq: 0,
            loading_query: None,
            history: Vec::new(),
        }
    }
}

pub(super) struct GroupsState {
    pub expanded_nodes: Option<String>,
    pub expanded_all_nodes: HashSet<String>,
    pub expand_seq: u64,
    pub source_modal: Option<String>,
    pub source_applying: bool,
    pub switching_target: Option<(String, String)>,
    pub testing_id: Option<String>,
    pub latency_results: HashMap<String, String>,
    pub testing_policy: Option<String>,
    pub policy_latency_results: HashMap<String, String>,
    pub local_proxy_applying: bool,
    pub subscription_proxies: Vec<crate::surge::proxies::SubscriptionProxyItem>,
    pub subscription_proxies_loaded: bool,
    pub subscription_proxies_loading: bool,
    pub local_proxies_expanded: bool,
    pub local_proxies_show_all: bool,
}

impl Default for GroupsState {
    fn default() -> Self {
        Self {
            expanded_nodes: None,
            expanded_all_nodes: HashSet::new(),
            expand_seq: 0,
            source_modal: None,
            source_applying: false,
            switching_target: None,
            testing_id: None,
            latency_results: HashMap::new(),
            testing_policy: None,
            policy_latency_results: HashMap::new(),
            local_proxy_applying: false,
            subscription_proxies: Vec::new(),
            subscription_proxies_loaded: false,
            subscription_proxies_loading: false,
            local_proxies_expanded: false,
            local_proxies_show_all: false,
        }
    }
}

pub(super) struct AppsCache {
    pub installed: Vec<InstalledApp>,
    pub icons: HashMap<String, Arc<Image>>,
    pub loaded: bool,
    pub scanning: bool,
}

impl Default for AppsCache {
    fn default() -> Self {
        Self {
            installed: Vec::new(),
            icons: HashMap::new(),
            loaded: false,
            scanning: false,
        }
    }
}

pub(super) struct TrafficState {
    pub loading: bool,
    pub zoom_start: f32,
    pub zoom_end: f32,
    pub zoom_drag: Option<ZoomDragState>,
    pub zoom_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub preset_override: Option<TrafficWindow>,
    pub expanded_apps: HashMap<String, u64>,
    pub expand_seq: u64,
    pub auto_refresh: bool,
    pub poll_seq: u64,
    pub recent_window: String,
    pub recent_req_count: usize,
    pub summary: Option<TrafficSummary>,
    pub stat_db: TrafficStatDb,
    pub process_breakdown: ProcessTrafficBreakdown,
    pub hourly: Option<HourlyTrafficReport>,
    pub dns_latency: Option<DnsLatencyReport>,
    pub rule_usage: Vec<RuleUsageStat>,
    pub telemetry_seq: u64,
    pub live: Vec<AppTrafficGroup>,
    pub host_explains: HashMap<String, RouteExplain>,
    pub host_explains_inflight: HashSet<String>,
    pub host_explain_epoch: u64,
}

pub(super) struct RoutesState {
    pub search_input: Entity<InputState>,
    pub new_rule_type: RuleType,
    // Collapsible Right Inspector (Edit Rule or Create Rule)
    pub inspector_open: bool,
    pub inspector_mounted: bool,
    pub inspector_slide_from_edge: bool,
    pub inspector_unmount_seq: u64,
    pub inspector_mode: Option<InspectorMode>,
    pub inspector_seq: u64,
    pub inspector_app_picker_open: bool,
    // Precomputed O(1) render caches (avoid per-frame allocations during animations)
    pub cached_pending_changes: Vec<ChangeItem>,
    pub cached_dirty_ids: HashSet<u64>,
    pub cached_rule_hits: HashMap<u64, u64>,
    pub cached_total_personal_hits: u64,
    pub cached_max_personal_hits: u64,
    pub cached_rule_icons: HashMap<u64, Arc<Image>>,
    // Create Rule form state
    pub composer_type: RuleType,
    pub composer_group: String,
    pub composer_flags: String,
    pub composer_error: Option<String>,
    pub composer_value_input: Entity<InputState>,
    pub composer_note_input: Entity<InputState>,
    // Edit Rule form state
    pub edit_type: RuleType,
    pub edit_group: String,
    pub edit_flags: String,
    pub edit_error: Option<String>,
    pub edit_value_input: Entity<InputState>,
    pub edit_note_input: Entity<InputState>,
    // Filtering & inline quick policy picker
    pub filter_group_id: Option<String>,
    pub kind_filter: RuleKindFilter,
    pub only_enabled_filter: bool,
    pub editing_rule_id: Option<u64>,
    pub picker_seq: u64,
    pub highlighted_rule_value: Option<String>,
    pub highlight_seq: u64,
    // Service bundles on-demand bar
    pub bundles_open: bool,
    pub selected_bundle_id: Option<&'static str>,
    pub bundle_seq: u64,
}
