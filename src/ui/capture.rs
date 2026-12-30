//! Controller methods for the Traffic Capture & Quick-Routing workbench.

use super::state::{
    AppRouteScope, CaptureExitSelection, CaptureFilter, CapturePhase, ExitPickerTab,
    WinProcessMatch,
};
use super::*;
use crate::surge::capture::{
    CaptureMode, CapturedAppSummary, CapturedRequest, DomainMatchKind, DomainTier,
    SubscriptionExitOption, SummarizedDomainGroup, build_subscription_exit_options,
    extract_root_domain, is_related_to_target, merge_one_request, normalize_capture_url,
    open_capture_url, summarize_capture,
};
use crate::surge::group_source::GroupSourceTarget;
use std::time::Instant;

#[derive(Clone, Debug)]
pub(super) struct PlannedCaptureRule {
    pub is_modify: bool,
    pub from_group: Option<String>,
    pub rule_type: RuleType,
    pub value: String,
    pub policy: String,
    pub extra_flags: String,
    pub note: String,
}

#[derive(Clone, Debug)]
pub(super) struct EffectiveCaptureExit {
    pub policy_name: String,
    pub display_label: String,
    pub sub_badge: String,
    pub will_create_group: bool,
    pub group_target: Option<GroupSourceTarget>,
    pub mihomo_provider_name: Option<String>,
    pub pinned_node: Option<String>,
}

pub(super) fn format_capture_duration(secs: u64) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

impl SurgePilotApp {
    pub(super) fn capture_subscription_options(&self) -> Vec<SubscriptionExitOption> {
        build_subscription_exit_options(
            &self.external_resources,
            &self.workspace.groups,
            self.subs.privacy_mode,
        )
    }

    pub(super) fn capture_current_domains(&self) -> &[SummarizedDomainGroup] {
        match self.capture.mode {
            CaptureMode::Web => &self.capture.summary.web_domains,
            CaptureMode::App => self
                .capture_selected_app()
                .map(|a| a.domains.as_slice())
                .unwrap_or(&[]),
        }
    }

    pub(super) fn capture_current_domains_mut(&mut self) -> Option<&mut Vec<SummarizedDomainGroup>> {
        match self.capture.mode {
            CaptureMode::Web => Some(&mut self.capture.summary.web_domains),
            CaptureMode::App => {
                let key = self.capture.selected_app_key.clone();
                let apps = &mut self.capture.summary.apps;
                if let Some(k) = key {
                    apps.iter_mut()
                        .find(|a| a.app_key == k)
                        .map(|a| &mut a.domains)
                } else {
                    apps.first_mut().map(|a| &mut a.domains)
                }
            }
        }
    }

    pub(super) fn capture_selected_app(&self) -> Option<&CapturedAppSummary> {
        if let Some(ref key) = self.capture.selected_app_key {
            if let Some(app) = self.capture.summary.apps.iter().find(|a| &a.app_key == key) {
                return Some(app);
            }
        }
        self.capture.summary.apps.first()
    }

    pub(super) fn capture_effective_exit(&self, cx: &App) -> EffectiveCaptureExit {
        match &self.capture.exit_selection {
            CaptureExitSelection::Group(gid) => {
                let g = self.workspace.groups.iter().find(|x| x.id == *gid);
                let label = g.map(|x| x.label.clone()).unwrap_or_else(|| gid.clone());
                let sub_badge = g
                    .map(|x| {
                        if x.selected_node.is_empty() {
                            x.kind.clone()
                        } else {
                            x.selected_node.clone()
                        }
                    })
                    .unwrap_or_default();
                EffectiveCaptureExit {
                    policy_name: gid.clone(),
                    display_label: label,
                    sub_badge,
                    will_create_group: false,
                    group_target: None,
                    mihomo_provider_name: None,
                    pinned_node: None,
                }
            }
            CaptureExitSelection::Subscription {
                resource_id,
                pinned_node,
            } => {
                let subs = self.capture_subscription_options();
                if let Some(opt) = subs.iter().find(|s| s.resource_id == *resource_id).or_else(|| subs.first()) {
                    let will_create = opt.existing_group.is_none();
                    let custom_name = self.capture.custom_group_input.read(cx).value().trim().to_string();
                    let policy_name = if let Some(ref existing) = opt.existing_group {
                        existing.clone()
                    } else if !custom_name.is_empty() {
                        custom_name
                    } else {
                        opt.suggested_group_name.clone()
                    };
                    let display_label = if will_create {
                        format!("{policy_name} (新建订阅组)")
                    } else {
                        format!("{policy_name} (订阅组)")
                    };
                    let sub_badge = match pinned_node {
                        Some(node) if !node.is_empty() => node.clone(),
                        _ => format!("默认: {}", opt.default_node),
                    };
                    EffectiveCaptureExit {
                        policy_name,
                        display_label,
                        sub_badge,
                        will_create_group: will_create,
                        group_target: Some(opt.group_target.clone()),
                        mihomo_provider_name: opt.mihomo_provider_name.clone(),
                        pinned_node: pinned_node.clone(),
                    }
                } else {
                    // Fallback to Proxy / first group when config has no separate proxy subscriptions.
                    let fallback = self
                        .workspace
                        .groups
                        .iter()
                        .find(|g| g.id == "Proxy")
                        .or_else(|| self.workspace.groups.first());
                    let gid = fallback
                        .map(|g| g.id.clone())
                        .unwrap_or_else(|| "Proxy".to_string());
                    let sub = fallback
                        .map(|g| g.selected_node.clone())
                        .unwrap_or_default();
                    EffectiveCaptureExit {
                        policy_name: gid.clone(),
                        display_label: gid,
                        sub_badge: sub,
                        will_create_group: false,
                        group_target: None,
                        mihomo_provider_name: None,
                        pinned_node: None,
                    }
                }
            }
        }
    }

    pub(super) fn capture_planned_rules(&self, cx: &App) -> Vec<PlannedCaptureRule> {
        let exit = self.capture_effective_exit(cx);
        let note = self.capture.note_input.read(cx).value().trim().to_string();
        let is_mihomo = Self::services(cx).capabilities.is_mihomo;
        let mut out = Vec::new();

        if self.capture.mode == CaptureMode::App
            && self.capture.app_route_scope == AppRouteScope::WholeApp
        {
            if let Some(app) = self.capture_selected_app() {
                let value = if is_mihomo {
                    match self.capture.win_process_match {
                        WinProcessMatch::Name => app.exe_name.clone(),
                        WinProcessMatch::Path => {
                            if !app.full_path.is_empty() {
                                app.full_path.clone()
                            } else {
                                app.exe_name.clone()
                            }
                        }
                    }
                } else {
                    app.rule_value_default.clone()
                };
                if !value.is_empty() {
                    let extra_flags = if !is_mihomo && self.capture.app_include_children {
                        "include-children".to_string()
                    } else {
                        String::new()
                    };
                    out.push(PlannedCaptureRule {
                        is_modify: app.existing_override.is_some(),
                        from_group: app.existing_override.clone(),
                        rule_type: RuleType::ProcessName,
                        value,
                        policy: exit.policy_name,
                        extra_flags,
                        note: if note.is_empty() {
                            format!("来自捕获: {}", app.display_name)
                        } else {
                            note
                        },
                    });
                }
            }
            return out;
        }

        let domains = self.capture_current_domains();
        for d in domains {
            let checked_subs: Vec<_> = d.subdomains.iter().filter(|s| s.checked).collect();
            if !d.checked && checked_subs.is_empty() {
                continue;
            }
            let extra_flags = if !is_mihomo && self.capture.batch_extended_matching {
                "extended-matching".to_string()
            } else {
                String::new()
            };
            if d.checked
                && (d.match_kind == DomainMatchKind::Suffix
                    || checked_subs.len() == d.subdomains.len())
            {
                let (rt, val) = match d.match_kind {
                    DomainMatchKind::Suffix => (RuleType::DomainSuffix, d.root.clone()),
                    DomainMatchKind::Exact => (
                        RuleType::Domain,
                        d.subdomains
                            .first()
                            .map(|s| s.host.clone())
                            .unwrap_or_else(|| d.root.clone()),
                    ),
                };
                out.push(PlannedCaptureRule {
                    is_modify: d.existing_override.is_some(),
                    from_group: d.existing_override.clone(),
                    rule_type: rt,
                    value: val,
                    policy: exit.policy_name.clone(),
                    extra_flags,
                    note: note.clone(),
                });
            } else {
                for s in checked_subs {
                    out.push(PlannedCaptureRule {
                        is_modify: d.existing_override.is_some(),
                        from_group: d.existing_override.clone(),
                        rule_type: RuleType::Domain,
                        value: s.host.clone(),
                        policy: exit.policy_name.clone(),
                        extra_flags: extra_flags.clone(),
                        note: note.clone(),
                    });
                }
            }
        }
        out
    }

    pub(super) fn switch_capture_mode(&mut self, mode: CaptureMode, cx: &mut Context<Self>) {
        if self.capture.phase == CapturePhase::Recording {
            self.set_status("请先停止当前录制，再切换捕获模式", true, cx);
            return;
        }
        if self.capture.mode != mode {
            self.capture.mode = mode;
            self.capture.filter = CaptureFilter::All;
            self.capture.browser_menu_open = false;
            self.capture.app_picker_open = false;
            self.capture.preview_open = false;
            self.capture.exit_popover_open = false;
            if mode == CaptureMode::App {
                self.ensure_apps_scanned(cx);
            }
            cx.notify();
        }
    }

    pub(super) fn start_traffic_capture(
        &mut self,
        append: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.capture.phase == CapturePhase::Recording {
            return;
        }

        let raw_url = self.capture.url_input.read(cx).value().trim().to_string();
        let url_to_open = if self.capture.mode == CaptureMode::Web && !append && !raw_url.is_empty()
        {
            match normalize_capture_url(&raw_url) {
                Ok(u) => Some(u),
                Err(err) => {
                    self.set_status(err, true, cx);
                    return;
                }
            }
        } else {
            None
        };

        self.capture.is_appending = append;
        self.capture.phase = CapturePhase::Recording;
        self.capture.started_at = Some(Instant::now());
        self.capture.elapsed_secs = 0;
        self.capture.last_error = None;
        self.capture.browser_menu_open = false;
        self.capture.app_picker_open = false;
        self.capture.preview_open = false;
        self.capture.exit_popover_open = false;
        if !append {
            self.capture.raw_requests.clear();
            self.capture.live_feed.clear();
            self.capture.baseline_roots.clear();
            self.capture.filtered_noise_live = 0;
        }

        self.capture.poll_seq = self.capture.poll_seq.wrapping_add(1);
        let seq = self.capture.poll_seq;
        let browser = self.capture.browser_filter;
        let mode = self.capture.mode;
        let services = Self::services(cx);
        let telemetry = services.telemetry.clone();
        let target_root = url_to_open
            .as_deref()
            .map(|u| extract_root_domain(&crate::surge::normalize_input(u, RuleType::DomainSuffix)))
            .filter(|s| !s.is_empty());

        let _ = window;
        cx.notify();

        // Step 1: Capture pre-session watermark + background baseline, THEN launch real browser URL.
        let url_bg = url_to_open.clone();
        let init_task = cx.background_executor().spawn(async move {
            let snap_res = telemetry.fetch_capture_requests();
            let open_res = if let Some(ref u) = url_bg {
                Some(open_capture_url(u, browser))
            } else {
                None
            };
            (snap_res, open_res)
        });

        cx.spawn(async move |this, cx| {
            let (snap_res, open_res) = init_task.await;
            let proceed = this
                .update(cx, |app, cx| {
                    if app.capture.poll_seq != seq || app.capture.phase != CapturePhase::Recording {
                        return false;
                    }
                    match snap_res {
                        Ok(baseline_reqs) => {
                            let max_id = baseline_reqs
                                .iter()
                                .map(|r| r.numeric_id)
                                .max()
                                .unwrap_or(0);
                            app.capture.watermark_id = max_id;
                            if !append {
                                for r in &baseline_reqs {
                                    let root = extract_root_domain(&r.host);
                                    if !root.is_empty()
                                        && !target_root
                                            .as_deref()
                                            .is_some_and(|t| is_related_to_target(&root, t))
                                    {
                                        app.capture.baseline_roots.insert(root);
                                    }
                                }
                            }
                        }
                        Err(err) => {
                            app.capture.last_error = Some(err.clone());
                            app.set_status(err, true, cx);
                        }
                    }

                    match open_res {
                        Some(Ok(opened)) => {
                            app.set_status(
                                format!("已通过真实浏览器打开 {opened}，正在实时录制请求…"),
                                false,
                                cx,
                            );
                        }
                        Some(Err(err)) => {
                            app.set_status(format!("浏览器打开失败（仍在录制中）：{err}"), true, cx);
                        }
                        None => {
                            let msg = if append {
                                "已开始追加录制，切去操作后点「停止并归纳」合并新域名…"
                            } else if mode == CaptureMode::Web {
                                "已开始录制浏览器实时流量，请刷新或操作目标网页…"
                            } else {
                                "已开始录制 App 实时流量，请切到目标应用进行操作…"
                            };
                            app.set_status(msg, false, cx);
                        }
                    }
                    true
                })
                .unwrap_or(false);

            if !proceed {
                return;
            }

            // Step 2: Background polling loop (stays alive even when user navigates to other views!)
            let telemetry_loop = services.telemetry.clone();
            loop {
                cx.background_executor().timer(Duration::from_millis(650)).await;
                let still_active = this
                    .update(cx, |app, cx| {
                        if app.capture.poll_seq != seq || app.capture.phase != CapturePhase::Recording
                        {
                            return false;
                        }
                        if let Some(st) = app.capture.started_at {
                            app.capture.elapsed_secs = st.elapsed().as_secs();
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !still_active {
                    break;
                }

                let tel = telemetry_loop.clone();
                let fetched = cx
                    .background_executor()
                    .spawn(async move { tel.fetch_capture_requests() })
                    .await;

                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.capture.poll_seq != seq || app.capture.phase != CapturePhase::Recording
                        {
                            return false;
                        }
                        match fetched {
                            Ok(list) => {
                                app.capture.last_error = None;
                                app.ingest_capture_poll_batch(list);
                            }
                            Err(err) => {
                                app.capture.last_error = Some(err);
                            }
                        }
                        cx.notify();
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

    fn ingest_capture_poll_batch(&mut self, incoming: Vec<CapturedRequest>) {
        let watermark = self.capture.watermark_id;
        for req in incoming {
            let is_new = if watermark > 0 && req.numeric_id > 0 {
                req.numeric_id > watermark
            } else {
                !self.capture.raw_requests.contains_key(&req.id)
            };
            if is_new || self.capture.raw_requests.contains_key(&req.id) {
                merge_one_request(&mut self.capture.raw_requests, req);
            }
        }

        let mut feed: Vec<CapturedRequest> = self.capture.raw_requests.values().cloned().collect();
        feed.sort_by(|a, b| {
            b.numeric_id
                .cmp(&a.numeric_id)
                .then_with(|| b.start_unix_ms.cmp(&a.start_unix_ms))
        });

        let mut noise_cnt = 0usize;
        for r in &feed {
            let root = extract_root_domain(&r.host);
            if self.capture.baseline_roots.contains(&root) {
                noise_cnt += 1;
            }
        }
        self.capture.filtered_noise_live = noise_cnt;
        feed.truncate(30);
        self.capture.live_feed = feed;
    }

    pub(super) fn stop_traffic_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capture.phase != CapturePhase::Recording {
            return;
        }
        self.capture.poll_seq = self.capture.poll_seq.wrapping_add(1);
        let duration = self
            .capture
            .started_at
            .map(|t| t.elapsed().as_secs().max(1))
            .unwrap_or(self.capture.elapsed_secs.max(1));
        self.capture.last_duration_secs = duration;

        // Finalize synchronously from collected requests (already polled within last 650ms).
        let requests: Vec<CapturedRequest> = self.capture.raw_requests.values().cloned().collect();
        let target_url = self.capture.url_input.read(cx).value().trim().to_string();
        let prev_web = if self.capture.is_appending {
            Some(self.capture.summary.web_domains.clone())
        } else {
            None
        };

        let summary = summarize_capture(
            &requests,
            &self.capture.baseline_roots,
            self.capture.mode,
            &target_url,
            self.capture.browser_filter,
            self.capture.target_app_key.as_deref(),
            &self.workspace.rules,
            prev_web.as_deref(),
        );

        self.capture.summary = summary;
        self.capture.phase = CapturePhase::Done;
        self.capture.is_appending = false;
        self.capture.filter = CaptureFilter::All;

        // Select top captured app if in App mode (or keep previously selected if still present).
        if let Some(first_app) = self.capture.summary.apps.first() {
            let keep = self.capture.selected_app_key.as_ref().is_some_and(|k| {
                self.capture.summary.apps.iter().any(|a| &a.app_key == k)
            });
            if !keep {
                self.capture.selected_app_key = Some(first_app.app_key.clone());
            }
            if self.capture_selected_app().is_some() {
                self.capture.app_include_children = true;
            }
        } else {
            self.capture.selected_app_key = None;
        }

        // Populate sensible default batch note.
        let default_note = match self.capture.mode {
            CaptureMode::Web => {
                let host = crate::surge::normalize_input(&target_url, RuleType::DomainSuffix);
                if host.is_empty() {
                    self.capture
                        .summary
                        .web_domains
                        .first()
                        .map(|d| format!("来自捕获: {}", d.root))
                        .unwrap_or_else(|| "来自流量捕获".to_string())
                } else {
                    format!("来自捕获: {}", extract_root_domain(&host))
                }
            }
            CaptureMode::App => self
                .capture_selected_app()
                .map(|a| format!("来自捕获: {}", a.display_name))
                .unwrap_or_else(|| "来自 App 流量捕获".to_string()),
        };
        self.capture
            .note_input
            .update(cx, |inp, cx| inp.set_value(default_note, window, cx));

        // Sync default exit picker custom group input if subscription auto-create is selected.
        self.sync_capture_default_exit(window, cx);

        let domain_cnt = self.capture_current_domains().len();
        let req_cnt = self.capture.summary.total_requests;
        self.set_status(
            if req_cnt == 0 {
                "捕获已停止，期间未监测到新请求（请检查代理是否接管目标浏览器/App）".to_string()
            } else {
                format!(
                    "捕获完成（{}）· 归纳 {req_cnt} 次请求 → {domain_cnt} 个主域名",
                    format_capture_duration(duration)
                )
            },
            req_cnt == 0,
            cx,
        );
    }

    pub(super) fn cancel_traffic_capture(&mut self, cx: &mut Context<Self>) {
        self.capture.poll_seq = self.capture.poll_seq.wrapping_add(1);
        self.capture.phase = if self.capture.is_appending {
            CapturePhase::Done
        } else {
            CapturePhase::Idle
        };
        self.capture.is_appending = false;
        self.capture.started_at = None;
        self.set_status("已取消本次捕获", false, cx);
    }

    pub(super) fn sync_capture_default_exit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let subs = self.capture_subscription_options();
        match &self.capture.exit_selection {
            CaptureExitSelection::Subscription { resource_id, .. } => {
                if let Some(opt) = subs.iter().find(|s| s.resource_id == *resource_id) {
                    if opt.existing_group.is_none() {
                        let cur = self.capture.custom_group_input.read(cx).value().trim().to_string();
                        if cur.is_empty() {
                            self.capture.custom_group_input.update(cx, |inp, cx| {
                                inp.set_value(opt.suggested_group_name.clone(), window, cx)
                            });
                        }
                    }
                    return;
                }
            }
            CaptureExitSelection::Group(gid) => {
                if self.workspace.groups.iter().any(|g| g.id == *gid) {
                    return;
                }
            }
        }
        if let Some(first) = subs.first() {
            self.capture.exit_tab = ExitPickerTab::Subscription;
            self.capture.exit_selection = CaptureExitSelection::Subscription {
                resource_id: first.resource_id.clone(),
                pinned_node: None,
            };
            let suggested = first
                .existing_group
                .clone()
                .unwrap_or_else(|| first.suggested_group_name.clone());
            self.capture
                .custom_group_input
                .update(cx, |inp, cx| inp.set_value(suggested, window, cx));
        } else {
            let gid = self
                .workspace
                .groups
                .iter()
                .find(|g| g.id != "DIRECT" && g.id != "REJECT" && g.id != "DNS Relay")
                .or_else(|| self.workspace.groups.first())
                .map(|g| g.id.clone())
                .unwrap_or_else(|| "Proxy".to_string());
            self.capture.exit_tab = ExitPickerTab::Group;
            self.capture.exit_selection = CaptureExitSelection::Group(gid);
        }
    }

    pub(super) fn capture_select_subscription(
        &mut self,
        resource_id: String,
        suggested_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.capture.exit_selection = CaptureExitSelection::Subscription {
            resource_id,
            pinned_node: None,
        };
        self.capture.exit_node_drawer_open = false;
        self.capture
            .custom_group_input
            .update(cx, |inp, cx| inp.set_value(suggested_name, window, cx));
        cx.notify();
    }

    pub(super) fn capture_pin_subscription_node(
        &mut self,
        node: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let CaptureExitSelection::Subscription {
            ref mut pinned_node,
            ..
        } = self.capture.exit_selection
        {
            *pinned_node = node;
            cx.notify();
        }
    }

    pub(super) fn capture_select_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        self.capture.exit_selection = CaptureExitSelection::Group(group_id);
        self.capture.exit_popover_open = false;
        cx.notify();
    }

    pub(super) fn capture_toggle_root(&mut self, root: String, cx: &mut Context<Self>) {
        if let Some(list) = self.capture_current_domains_mut() {
            if let Some(d) = list.iter_mut().find(|x| x.root == root) {
                let next = !d.checked;
                d.checked = next;
                for s in &mut d.subdomains {
                    s.checked = next;
                }
            }
        }
        cx.notify();
    }

    pub(super) fn capture_toggle_subdomain(
        &mut self,
        root: String,
        host: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(list) = self.capture_current_domains_mut() {
            if let Some(d) = list.iter_mut().find(|x| x.root == root) {
                if let Some(s) = d.subdomains.iter_mut().find(|s| s.host == host) {
                    s.checked = !s.checked;
                }
                let all_checked = d.subdomains.iter().all(|s| s.checked);
                // On shared third-party CDNs, keep root unchecked so selecting subdomains emits exact DOMAIN rules!
                if d.tier == DomainTier::ThirdParty {
                    d.checked = false;
                } else {
                    d.checked = all_checked;
                }
            }
        }
        cx.notify();
    }

    pub(super) fn capture_toggle_expand(&mut self, root: String, cx: &mut Context<Self>) {
        if let Some(list) = self.capture_current_domains_mut() {
            if let Some(d) = list.iter_mut().find(|x| x.root == root) {
                d.expanded = !d.expanded;
            }
        }
        cx.notify();
    }

    pub(super) fn capture_toggle_match_kind(&mut self, root: String, cx: &mut Context<Self>) {
        if let Some(list) = self.capture_current_domains_mut() {
            if let Some(d) = list.iter_mut().find(|x| x.root == root) {
                d.match_kind = match d.match_kind {
                    DomainMatchKind::Suffix => DomainMatchKind::Exact,
                    DomainMatchKind::Exact => DomainMatchKind::Suffix,
                };
            }
        }
        cx.notify();
    }

    pub(super) fn capture_select_tier(
        &mut self,
        tier: DomainTier,
        checked: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(list) = self.capture_current_domains_mut() {
            for d in list.iter_mut().filter(|d| d.tier == tier) {
                d.checked = checked;
                for s in &mut d.subdomains {
                    s.checked = checked;
                }
            }
        }
        cx.notify();
    }

    fn refresh_capture_override_badges(&mut self) {
        let rules = &self.workspace.rules;
        let find_host = |host: &str| -> Option<String> {
            let needle = host.trim().to_ascii_lowercase();
            rules.iter().find_map(|r| {
                if !r.enabled || r.rule_type.is_app() {
                    return None;
                }
                let rv = r.value.trim().trim_matches('"').to_ascii_lowercase();
                let hit = match r.rule_type {
                    RuleType::Domain => needle == rv,
                    RuleType::DomainSuffix => needle == rv || needle.ends_with(&format!(".{rv}")),
                    RuleType::DomainKeyword => !rv.is_empty() && needle.contains(&rv),
                    RuleType::ProcessName => false,
                };
                hit.then(|| r.group.clone())
            })
        };

        for d in &mut self.capture.summary.web_domains {
            d.existing_override = find_host(&d.root);
            if let Some(ref g) = d.existing_override {
                d.route_group = g.clone();
                d.route_source = "个人规则".to_string();
            }
        }
        for app in &mut self.capture.summary.apps {
            let candidates = [
                app.app_key.trim().trim_end_matches('/').to_ascii_lowercase(),
                app.exe_name.trim().to_ascii_lowercase(),
                app.full_path.trim().to_ascii_lowercase(),
            ];
            app.existing_override = rules.iter().find_map(|r| {
                if !r.enabled || !r.rule_type.is_app() {
                    return None;
                }
                let rv = r
                    .value
                    .trim()
                    .trim_matches('"')
                    .trim_end_matches('/')
                    .to_ascii_lowercase();
                candidates
                    .iter()
                    .any(|c| !c.is_empty() && (c == &rv || c.starts_with(&format!("{rv}/"))))
                    .then(|| r.group.clone())
            });
            for d in &mut app.domains {
                d.existing_override = find_host(&d.root);
                if let Some(ref g) = d.existing_override {
                    d.route_group = g.clone();
                    d.route_source = "个人规则".to_string();
                }
            }
        }
    }

    pub(super) fn apply_capture_rules(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.capture.applying {
            self.set_status("正在应用上一项配置变更，请稍候", true, cx);
            return;
        }
        if let Some(ref err) = self.workspace.error {
            self.set_status(format!("只读模式无法写入：{err}"), true, cx);
            return;
        }
        if self.dns.has_draft() {
            self.set_status("存在未保存的 Host 草稿，请先保存或放弃后再应用", true, cx);
            return;
        }

        let planned = self.capture_planned_rules(cx);
        if planned.is_empty() {
            self.set_status("请至少勾选 1 个域名或选择整 App", true, cx);
            return;
        }
        let exit = self.capture_effective_exit(cx);
        let note = self.capture.note_input.read(cx).value().trim().to_string();
        let batch_items: Vec<(RuleType, String, String)> = planned
            .iter()
            .map(|r| (r.rule_type, r.value.clone(), r.extra_flags.clone()))
            .collect();

        // Draft mode: allow staging rules to existing groups, but block creating new subscription policy groups.
        if self.workspace.is_draft_mode {
            if exit.will_create_group {
                self.set_status(
                    "草稿模式下无法新建订阅策略组，请切换至正式模式或改选「已有策略组」",
                    true,
                    cx,
                );
                return;
            }
            match self
                .workspace
                .upsert_batch_with_options(&batch_items, &exit.policy_name, &note)
            {
                Ok(n) => {
                    self.capture.preview_open = false;
                    self.capture.exit_popover_open = false;
                    self.refresh_capture_override_badges();
                    self.stage_change(
                        format!("流量捕获：已添加 {n} 条规则 →「{}」", exit.policy_name),
                        cx,
                    );
                }
                Err(err) => self.set_status(err, true, cx),
            }
            return;
        }

        // Live mode: create subscription select group if needed (Option A), optionally pin node, upsert batch & publish!
        let mut candidate = self.workspace.clone();
        let before_rules = self.saved.rules.clone();
        let rule_count = batch_items.len();
        let policy_name = exit.policy_name.clone();
        let will_create = exit.will_create_group;
        let group_target = exit.group_target.clone();
        let mihomo_provider = exit.mihomo_provider_name.clone();
        let pinned_node = exit.pinned_node.clone();

        self.capture.applying = true;
        self.busy = true;
        self.status_message = if will_create {
            format!("正在备份、新建订阅策略组「{policy_name}」并应用 {rule_count} 条规则…").into()
        } else {
            format!("正在备份并应用 {rule_count} 条分流规则至「{policy_name}」…").into()
        };
        self.status_is_error = false;
        cx.notify();

        let services = Self::services(cx);
        let policy_bg = policy_name.clone();
        let before_bg = before_rules.clone();
        let task = cx.background_executor().spawn(async move {
            let mut pin_warning: Option<String> = None;

            if will_create {
                let target = group_target.unwrap_or(GroupSourceTarget::AllProxies);
                if let Err(err) = candidate.create_subscription_policy_group(
                    &policy_bg,
                    &target,
                    mihomo_provider.as_deref(),
                ) {
                    return (candidate, Err(err), None, services.backups.list_backups(), None);
                }
            }

            if let Some(ref node) = pinned_node {
                if let Err(err) = services.routing.select_group_option(&policy_bg, node) {
                    pin_warning = Some(format!("节点切换提示：{err}"));
                }
            }

            if let Err(err) = candidate.upsert_batch_with_options(&batch_items, &policy_bg, &note)
            {
                return (candidate, Err(err), None, services.backups.list_backups(), pin_warning);
            }

            let pub_res = candidate.publish(&before_bg);
            let resources = if pub_res.is_ok() {
                candidate.groups = services.routing.list_policy_groups();
                Some(services.resources.fetch_resources(
                    &candidate.active_profile_name,
                    &candidate.groups,
                ))
            } else {
                None
            };
            (
                candidate,
                pub_res,
                resources,
                services.backups.list_backups(),
                pin_warning,
            )
        });

        cx.spawn(async move |this, cx| {
            let (candidate, result, resources, backups, pin_warning) = task.await;
            let _ = this.update(cx, move |app, cx| {
                app.capture.applying = false;
                app.busy = false;
                app.backups = backups;
                app.backups_panel.invalidate_caches();
                match result {
                    Ok(routes) => {
                        let mut prev_history = app.workspace.history.clone();
                        prev_history.push(before_rules);
                        if prev_history.len() > 30 {
                            prev_history.remove(0);
                        }
                        app.workspace = candidate;
                        app.workspace.history = prev_history;
                        app.saved = app.workspace.clone();
                        if let Some(list) = resources {
                            app.external_resources = list;
                        }
                        app.subs.invalidate_preview();
                        app.invalidate_traffic_host_explains();
                        app.sync_floating_bar_state();
                        app.capture.preview_open = false;
                        app.capture.exit_popover_open = false;
                        app.refresh_capture_override_badges();
                        if !routes.is_empty() {
                            app.diag.history = routes;
                        }
                        let prefix = if will_create {
                            format!("已新建订阅策略组「{policy_name}」并")
                        } else {
                            String::new()
                        };
                        let extra = pin_warning
                            .map(|w| format!("（{w}）"))
                            .unwrap_or_default();
                        app.set_status(
                            format!(
                                "{prefix}应用 {rule_count} 条规则 →「{policy_name}」并重载生效{extra}"
                            ),
                            false,
                            cx,
                        );
                    }
                    Err(err) => {
                        if candidate.error.is_some() {
                            app.workspace.error = candidate.error.clone();
                            app.saved.error = candidate.error;
                        }
                        app.set_status(format!("应用失败 · {err}"), true, cx);
                    }
                }
            });
        })
        .detach();
    }
}
