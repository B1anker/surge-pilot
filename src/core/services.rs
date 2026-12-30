//! Composition root (`AppServices`) and concrete adapters implementing `core::ports`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui_kit::Global;

use super::ports::{
    BackupPort, EngineCapabilities, HostPort, ResourcePort, RoutingPort, TelemetryPort,
    UpdaterPort,
};
use crate::surge::backups::{self, BackupEntry, RestoreSummary};
use crate::surge::desktop::{self, DownloadProgress, UpdateInfo};
use crate::surge::hosts::{self, DnsDiagnosis, Entry, Hosts};
use crate::surge::resources::{self, ExternalResource, ResourceUpdate};
use crate::surge::{
    self, DnsLatencyReport, PolicyGroup, RecentTrafficSnapshot, RouteExplain,
    TrafficDashboardBundle,
};

/// Application-wide dependency injection container.
///
/// Registered once in `main.rs` via `cx.set_global(AppServices::live())`, cheaply
/// cloneable into GPUI background tasks, and replaceable with mock adapters in tests.
#[derive(Clone)]
pub struct AppServices {
    pub capabilities: EngineCapabilities,
    pub routing: Arc<dyn RoutingPort>,
    pub telemetry: Arc<dyn TelemetryPort>,
    pub resources: Arc<dyn ResourcePort>,
    pub hosts: Arc<dyn HostPort>,
    pub backups: Arc<dyn BackupPort>,
    pub updater: Arc<dyn UpdaterPort>,
}

impl Global for AppServices {}

impl AppServices {
    /// Assembles the production service graph for the detected backend (`Surge` or `mihomo`).
    pub fn live() -> Self {
        let capabilities = EngineCapabilities::detect();
        let routing: Arc<dyn RoutingPort> = if capabilities.is_mihomo {
            Arc::new(MihomoRoutingAdapter)
        } else {
            Arc::new(SurgeRoutingAdapter)
        };
        let telemetry: Arc<dyn TelemetryPort> = if capabilities.is_mihomo {
            Arc::new(MihomoTelemetryAdapter)
        } else {
            Arc::new(SurgeTelemetryAdapter)
        };
        let resources: Arc<dyn ResourcePort> = if capabilities.is_mihomo {
            Arc::new(MihomoResourceAdapter)
        } else {
            Arc::new(SurgeResourceAdapter)
        };
        Self {
            capabilities,
            routing,
            telemetry,
            resources,
            hosts: Arc::new(DefaultHostAdapter),
            backups: Arc::new(DefaultBackupAdapter),
            updater: Arc::new(DesktopUpdaterAdapter),
        }
    }
}

struct SurgeRoutingAdapter;

impl RoutingPort for SurgeRoutingAdapter {
    fn is_ready(&self) -> bool {
        surge::has_surge_cli()
    }

    fn list_policy_groups(&self) -> Vec<PolicyGroup> {
        surge::get_live_policy_groups()
    }

    fn select_group_option(&self, group_name: &str, option: &str) -> Result<(), String> {
        surge::select_policy_group_option(group_name, option)
    }

    fn test_group_latency(&self, group_name: &str) -> Result<String, String> {
        surge::test_policy_group_latency(group_name)
    }

    fn test_policy_latency(&self, policy_name: &str) -> Result<String, String> {
        surge::test_single_policy_latency(policy_name)
    }

    fn explain_domain(&self, domain: &str) -> Result<RouteExplain, String> {
        surge::explain_domain_via_cli(domain)
    }
}

struct MihomoRoutingAdapter;

impl RoutingPort for MihomoRoutingAdapter {
    fn is_ready(&self) -> bool {
        surge::mihomo::is_api_reachable()
    }

    fn list_policy_groups(&self) -> Vec<PolicyGroup> {
        surge::mihomo::get_live_policy_groups()
    }

    fn select_group_option(&self, group_name: &str, option: &str) -> Result<(), String> {
        surge::mihomo::select_policy_group_option(group_name, option)
    }

    fn test_group_latency(&self, group_name: &str) -> Result<String, String> {
        surge::mihomo::test_policy_group_latency(group_name)
    }

    fn test_policy_latency(&self, policy_name: &str) -> Result<String, String> {
        surge::mihomo::test_single_policy_latency(policy_name)
    }

    fn explain_domain(&self, domain: &str) -> Result<RouteExplain, String> {
        surge::mihomo::explain_domain(domain)
    }
}

struct SurgeTelemetryAdapter;

impl TelemetryPort for SurgeTelemetryAdapter {
    fn ensure_recorder(&self) {}

    fn fetch_live_traffic(&self) -> RecentTrafficSnapshot {
        surge::fetch_live_traffic_snapshot()
    }

    fn fetch_dashboard(&self, include_usage: bool) -> TrafficDashboardBundle {
        surge::fetch_traffic_dashboard(include_usage)
    }

    fn fetch_dns_latency(&self) -> Option<DnsLatencyReport> {
        surge::fetch_dns_latency()
    }

    fn fetch_capture_requests(&self) -> Result<Vec<crate::surge::capture::CapturedRequest>, String> {
        surge::capture::fetch_capture_requests()
    }
}

struct MihomoTelemetryAdapter;

impl TelemetryPort for MihomoTelemetryAdapter {
    fn ensure_recorder(&self) {
        surge::mihomo::ensure_traffic_recorder();
    }

    fn fetch_live_traffic(&self) -> RecentTrafficSnapshot {
        surge::mihomo::fetch_live_traffic_snapshot()
    }

    fn fetch_dashboard(&self, include_usage: bool) -> TrafficDashboardBundle {
        surge::mihomo::fetch_traffic_dashboard(include_usage)
    }

    fn fetch_dns_latency(&self) -> Option<DnsLatencyReport> {
        surge::mihomo::fetch_dns_latency()
    }

    fn fetch_capture_requests(&self) -> Result<Vec<crate::surge::capture::CapturedRequest>, String> {
        surge::mihomo::fetch_capture_requests()
    }
}

struct SurgeResourceAdapter;

impl ResourcePort for SurgeResourceAdapter {
    fn fetch_resources(
        &self,
        active_profile_name: &str,
        groups: &[PolicyGroup],
    ) -> Vec<ExternalResource> {
        resources::fetch_external_resources_with_groups(active_profile_name, groups)
    }

    fn update_resources(
        &self,
        resource: Option<&ExternalResource>,
        active_profile_name: &str,
        groups: &[PolicyGroup],
    ) -> Result<ResourceUpdate, String> {
        resources::update_external_resources(resource, active_profile_name, groups)
    }
}

struct MihomoResourceAdapter;

impl ResourcePort for MihomoResourceAdapter {
    fn fetch_resources(
        &self,
        active_profile_name: &str,
        groups: &[PolicyGroup],
    ) -> Vec<ExternalResource> {
        surge::mihomo::fetch_external_resources_with_groups(active_profile_name, groups)
    }

    fn update_resources(
        &self,
        resource: Option<&ExternalResource>,
        active_profile_name: &str,
        groups: &[PolicyGroup],
    ) -> Result<ResourceUpdate, String> {
        surge::mihomo::update_external_resources(resource, active_profile_name, groups)
    }
}

struct DefaultHostAdapter;

impl HostPort for DefaultHostAdapter {
    fn load_hosts(&self) -> Result<Hosts, String> {
        Hosts::load()
    }

    fn diagnose_domain(&self, raw: &str, entries: &[Entry]) -> Result<DnsDiagnosis, String> {
        hosts::diagnose_domain(raw, entries)
    }
}

struct DefaultBackupAdapter;

impl BackupPort for DefaultBackupAdapter {
    fn list_backups(&self) -> Vec<BackupEntry> {
        backups::list_backups()
    }

    fn create_backup(&self, note: &str) -> Result<String, String> {
        backups::create_surge_backup_with_note(note)
    }

    fn restore_backup(
        &self,
        backup: &BackupEntry,
        active_profile_name: &str,
    ) -> Result<RestoreSummary, String> {
        backups::restore_backup_to_live(backup, active_profile_name)
    }

    fn delete_backup(&self, backup: &BackupEntry) -> Result<(), String> {
        backups::delete_backup(backup)
    }

    fn prune_auto_backups(&self, keep_latest: usize) -> Result<usize, String> {
        backups::prune_old_auto_backups(keep_latest)
    }
}

struct DesktopUpdaterAdapter;

impl UpdaterPort for DesktopUpdaterAdapter {
    fn fetch_latest_release(&self) -> Result<UpdateInfo, String> {
        desktop::fetch_latest_release()
    }

    fn download_and_stage(
        &self,
        info: &UpdateInfo,
        staging_root: &Path,
        progress: &Arc<Mutex<DownloadProgress>>,
    ) -> Result<PathBuf, String> {
        desktop::download_and_stage_with_progress(info, staging_root, progress)
    }

    fn spawn_apply_update(&self, staged_path: &Path, new_version: &str) -> Result<(), String> {
        desktop::spawn_apply_update(staged_path, new_version)
    }

    fn take_post_update_notice(&self) -> Option<String> {
        desktop::take_post_update_notice()
    }

    fn should_auto_check(&self, now_unix: u64, interval_secs: u64) -> bool {
        desktop::should_auto_check(now_unix, interval_secs)
    }

    fn mark_check_attempt(&self, now_unix: u64) {
        desktop::mark_update_check_attempt(now_unix);
    }

    fn open_external_url(&self, url: &str) -> Result<(), String> {
        desktop::open_external_url(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surge::desktop::DownloadStage;

    struct FakeRouting;
    impl RoutingPort for FakeRouting {
        fn is_ready(&self) -> bool {
            true
        }
        fn list_policy_groups(&self) -> Vec<PolicyGroup> {
            vec![]
        }
        fn select_group_option(&self, _group_name: &str, _option: &str) -> Result<(), String> {
            Ok(())
        }
        fn test_group_latency(&self, group_name: &str) -> Result<String, String> {
            Ok(format!("{group_name}: 18 ms"))
        }
        fn test_policy_latency(&self, policy_name: &str) -> Result<String, String> {
            Ok(format!("{policy_name}: 18 ms"))
        }
        fn explain_domain(&self, domain: &str) -> Result<RouteExplain, String> {
            Ok(RouteExplain {
                query: domain.to_string(),
                matched_rule: format!("DOMAIN,{domain},DIRECT"),
                ruleset_name: String::new(),
                matched_subrule: String::new(),
                rule_source: "mock.conf:1".to_string(),
                policy_group: "DIRECT".to_string(),
                final_node: "DIRECT (DIRECT)".to_string(),
                duration: "0.1 ms".to_string(),
            })
        }
    }

    struct FakeTelemetry;
    impl TelemetryPort for FakeTelemetry {
        fn ensure_recorder(&self) {}
        fn fetch_live_traffic(&self) -> RecentTrafficSnapshot {
            RecentTrafficSnapshot::default()
        }
        fn fetch_dashboard(&self, _include_usage: bool) -> TrafficDashboardBundle {
            TrafficDashboardBundle::default()
        }
        fn fetch_dns_latency(&self) -> Option<DnsLatencyReport> {
            None
        }
        fn fetch_capture_requests(
            &self,
        ) -> Result<Vec<crate::surge::capture::CapturedRequest>, String> {
            Ok(Vec::new())
        }
    }

    struct FakeUpdater;
    impl UpdaterPort for FakeUpdater {
        fn fetch_latest_release(&self) -> Result<UpdateInfo, String> {
            Ok(UpdateInfo {
                tag: "v9.9.9".into(),
                version: "9.9.9".into(),
                html_url: "https://github.com/B1anker/surge-pilot/releases/tag/v9.9.9".into(),
                published_at: "2026-12-30".into(),
                body: "### Highlights\n- Faster updates\n".into(),
                asset_name: "Surge-Pilot-9.9.9-macos-arm64.dmg".into(),
                asset_url: "https://github.com/B1anker/surge-pilot/releases/download/v9.9.9/Surge-Pilot-9.9.9-macos-arm64.dmg".into(),
                asset_size: 1024,
                sha256: None,
            })
        }
        fn download_and_stage(
            &self,
            info: &UpdateInfo,
            staging_root: &Path,
            progress: &Arc<Mutex<DownloadProgress>>,
        ) -> Result<PathBuf, String> {
            if let Ok(mut p) = progress.lock() {
                p.downloaded_bytes = info.asset_size;
                p.total_bytes = info.asset_size;
                p.stage = DownloadStage::Extracting;
            }
            Ok(staging_root.join("Surge Pilot.app"))
        }
        fn spawn_apply_update(&self, _staged_path: &Path, _new_version: &str) -> Result<(), String> {
            Ok(())
        }
        fn take_post_update_notice(&self) -> Option<String> {
            Some("已自动更新到 v9.9.9".into())
        }
        fn should_auto_check(&self, _now_unix: u64, _interval_secs: u64) -> bool {
            false
        }
        fn mark_check_attempt(&self, _now_unix: u64) {}
        fn open_external_url(&self, _url: &str) -> Result<(), String> {
            Ok(())
        }
    }

    struct FakeBackups;
    impl BackupPort for FakeBackups {
        fn list_backups(&self) -> Vec<BackupEntry> {
            vec![]
        }
        fn create_backup(&self, note: &str) -> Result<String, String> {
            Ok(format!("Manual_{note}"))
        }
        fn restore_backup(
            &self,
            _backup: &BackupEntry,
            _active_profile_name: &str,
        ) -> Result<RestoreSummary, String> {
            Err("not used".into())
        }
        fn delete_backup(&self, _backup: &BackupEntry) -> Result<(), String> {
            Ok(())
        }
        fn prune_auto_backups(&self, _keep_latest: usize) -> Result<usize, String> {
            Ok(3)
        }
    }

    #[test]
    fn services_support_mock_port_injection_without_cli_or_network() {
        let mut services = AppServices::live();
        services.routing = Arc::new(FakeRouting);
        services.telemetry = Arc::new(FakeTelemetry);
        services.backups = Arc::new(FakeBackups);
        services.updater = Arc::new(FakeUpdater);

        let exp = services.routing.explain_domain("feishu.cn").unwrap();
        assert_eq!(exp.policy_group, "DIRECT");
        assert_eq!(
            services.routing.test_group_latency("Proxy").unwrap(),
            "Proxy: 18 ms"
        );
        assert_eq!(services.backups.create_backup("test").unwrap(), "Manual_test");
        assert_eq!(services.backups.prune_auto_backups(10).unwrap(), 3);

        let release = services.updater.fetch_latest_release().unwrap();
        let prog = Arc::new(Mutex::new(DownloadProgress::default()));
        let staged = services
            .updater
            .download_and_stage(&release, Path::new("/tmp/sp-test"), &prog)
            .unwrap();
        assert!(staged.ends_with("Surge Pilot.app"));
        assert_eq!(prog.lock().unwrap().fraction(), 1.0);
        assert_eq!(
            services.updater.take_post_update_notice().as_deref(),
            Some("已自动更新到 v9.9.9")
        );
    }

    #[test]
    fn detected_capabilities_match_active_platform() {
        let caps = EngineCapabilities::detect();
        assert!(!caps.backend_name.is_empty());
        assert_eq!(caps.supports_core_lifecycle, caps.is_mihomo);
        assert_eq!(caps.supports_host_sections, !caps.is_mihomo);
        assert_eq!(
            caps.supports_in_app_update,
            cfg!(any(target_os = "macos", target_os = "windows"))
        );
    }
}
