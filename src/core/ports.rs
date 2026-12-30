//! Orthogonal backend and platform capability ports for dependency injection.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::surge::backups::{BackupEntry, RestoreSummary};
use crate::surge::desktop::{DownloadProgress, UpdateInfo};
use crate::surge::hosts::{DnsDiagnosis, Entry, Hosts};
use crate::surge::resources::{ExternalResource, ResourceUpdate};
use crate::surge::{
    DnsLatencyReport, PolicyGroup, RecentTrafficSnapshot, RouteExplain, TrafficDashboardBundle,
};

/// Data-driven capability flags describing what the active proxy backend and OS support.
/// UI components inspect these flags instead of scattering `cfg!(target_os = ...)` or
/// backend name checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineCapabilities {
    pub backend_name: &'static str,
    pub is_mihomo: bool,
    pub supports_core_lifecycle: bool,
    pub supports_host_sections: bool,
    pub supports_in_app_update: bool,
}

impl EngineCapabilities {
    pub fn detect() -> Self {
        let is_mihomo = crate::surge::is_mihomo_backend();
        Self {
            backend_name: crate::surge::backend_display_name(),
            is_mihomo,
            supports_core_lifecycle: is_mihomo,
            supports_host_sections: !is_mihomo,
            supports_in_app_update: cfg!(any(target_os = "macos", target_os = "windows")),
        }
    }
}

/// Live routing queries, policy groups, latency checks, and rule explanation.
pub trait RoutingPort: Send + Sync {
    fn is_ready(&self) -> bool;
    fn list_policy_groups(&self) -> Vec<PolicyGroup>;
    fn select_group_option(&self, group_name: &str, option: &str) -> Result<(), String>;
    fn test_group_latency(&self, group_name: &str) -> Result<String, String>;
    fn test_policy_latency(&self, policy_name: &str) -> Result<String, String>;
    fn explain_domain(&self, domain: &str) -> Result<RouteExplain, String>;
}

/// Traffic snapshots, dashboard telemetry, and DNS latency metrics.
pub trait TelemetryPort: Send + Sync {
    fn ensure_recorder(&self);
    #[allow(dead_code)]
    fn fetch_live_traffic(&self) -> RecentTrafficSnapshot;
    fn fetch_dashboard(&self, include_usage: bool) -> TrafficDashboardBundle;
    fn fetch_dns_latency(&self) -> Option<DnsLatencyReport>;
    fn fetch_capture_requests(&self) -> Result<Vec<crate::surge::capture::CapturedRequest>, String>;
}

/// External subscriptions, rule-sets, and provider refresh operations.
pub trait ResourcePort: Send + Sync {
    fn fetch_resources(
        &self,
        active_profile_name: &str,
        groups: &[PolicyGroup],
    ) -> Vec<ExternalResource>;

    fn update_resources(
        &self,
        resource: Option<&ExternalResource>,
        active_profile_name: &str,
        groups: &[PolicyGroup],
    ) -> Result<ResourceUpdate, String>;
}

/// Local/remote Host overrides and live DNS diagnostics.
pub trait HostPort: Send + Sync {
    fn load_hosts(&self) -> Result<Hosts, String>;
    fn diagnose_domain(&self, raw: &str, entries: &[Entry]) -> Result<DnsDiagnosis, String>;
}

/// Managed profile backups and safe restore operations.
pub trait BackupPort: Send + Sync {
    fn list_backups(&self) -> Vec<BackupEntry>;
    fn create_backup(&self, note: &str) -> Result<String, String>;
    fn restore_backup(
        &self,
        backup: &BackupEntry,
        active_profile_name: &str,
    ) -> Result<RestoreSummary, String>;
    fn delete_backup(&self, backup: &BackupEntry) -> Result<(), String>;
    fn prune_auto_backups(&self, keep_latest: usize) -> Result<usize, String>;
}

/// Cross-platform in-app release checking, verified download staging, and self-apply.
pub trait UpdaterPort: Send + Sync {
    fn fetch_latest_release(&self) -> Result<UpdateInfo, String>;
    fn download_and_stage(
        &self,
        info: &UpdateInfo,
        staging_root: &Path,
        progress: &Arc<Mutex<DownloadProgress>>,
    ) -> Result<PathBuf, String>;
    fn spawn_apply_update(&self, staged_path: &Path, new_version: &str) -> Result<(), String>;
    fn take_post_update_notice(&self) -> Option<String>;
    fn should_auto_check(&self, now_unix: u64, interval_secs: u64) -> bool;
    fn mark_check_attempt(&self, now_unix: u64);
    fn open_external_url(&self, url: &str) -> Result<(), String>;
}
