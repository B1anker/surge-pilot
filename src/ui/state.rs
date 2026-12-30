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
use crate::surge::{
    AppTrafficGroup, ChangeItem, DnsLatencyReport, HourlyTrafficReport, ProcessTrafficBreakdown,
    RouteExplain, RuleType, RuleUsageStat, TrafficStatDb, TrafficSummary, TrafficWindow,
};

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
