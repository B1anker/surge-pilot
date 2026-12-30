use super::style::{
    Palette, animated_inspector_content, animated_panel, color_dot, spinning_icon, spring_chevron,
    spring_toggle_switch,
};
use super::*;
use crate::surge::hosts::{
    DnsDiagnosis, Edit, Entry, HostTreeItem, Hosts, group_host_entries, normalize_diag_domain,
};
use gpui_kit::component::chart::AreaChart;
use std::collections::{BTreeSet, HashSet};
mod diag_drawer;
mod form_drawer;
mod list;


const GROUP_PREVIEW_LIMIT: usize = 8;

const QUICK_PUBLIC_DNS: [(&str, &str); 4] = [
    ("223.5.5.5", "阿里 DNS"),
    ("119.29.29.29", "腾讯 DNSPod"),
    ("1.1.1.1", "Cloudflare"),
    ("8.8.8.8", "Google"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DnsDrawerMode {
    Diagnose,
    Create,
    Edit(usize),
}

#[derive(Clone)]
struct DnsLatencyPoint {
    index: usize,
    label: SharedString,
    ms: u32,
}

pub(super) struct Panel {
    data: Result<Hosts, String>,
    pub(super) staged: Option<Hosts>,
    draft_history: Vec<String>,
    pub(super) query: Entity<InputState>,
    // Batch edit toolbar state (only shown when 1+ rows are checked)
    address: Entity<InputState>,
    remote: bool,
    fixed: bool,
    selected: BTreeSet<usize>,
    pub(super) history: Vec<String>,
    confirm: bool,
    result: String,
    checking: bool,
    // Collapsible tree rule-group state
    group_mode: bool,
    expanded_groups: HashSet<String>,
    fully_expanded_groups: HashSet<String>,
    group_anim_seq: u64,
    // Optional on-demand DNS latency trend AreaChart toggle
    show_latency_chart: bool,
    // Unified Right Overlay Drawer (Diagnose / Create / Edit)
    pub(super) drawer_open: bool,
    drawer_mounted: bool,
    drawer_slide_from_edge: bool,
    drawer_unmount_seq: u64,
    drawer_seq: u64,
    drawer_mode: DnsDrawerMode,
    // Dedicated Create / Edit Host Rule form state (decoupled from top search bar!)
    form_domain: Entity<InputState>,
    form_target: Entity<InputState>,
    form_section: Option<String>,
    form_fixed: bool,
    form_error: Option<String>,
    form_delete_confirm: bool,
    // Real-time DNS Diagnosis state
    diag_seq: u64,
    diag_domain: String,
    diag_source_name: Option<String>,
    diagnosis: Option<DnsDiagnosis>,
    selected_upstream_ip: Option<String>,
    draft_as_wildcard: bool,
    _form_subs: Vec<Subscription>,
}

impl Panel {
    pub fn new(window: &mut Window, cx: &mut Context<SurgePilotApp>) -> (Self, Subscription) {
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索 Host 或输入域名按回车诊断 DNS…")
        });
        let address = cx
            .new(|cx| InputState::new(window, cx).placeholder("批量目标 DNS 或 IP，如 223.5.5.5"));
        let form_domain = cx.new(|cx| {
            InputState::new(window, cx).placeholder("例如 *.example.com 或 api.example.com")
        });
        let form_target = cx.new(|cx| {
            InputState::new(window, cx).placeholder("DNS 服务器 IP（如 223.5.5.5）或固定 IP")
        });

        let sub = cx.subscribe_in(&query, window, |app, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                app.dns.selected.clear();
                app.dns.confirm = false;
                app.dns.result.clear();
                cx.notify()
            }
            if matches!(ev, InputEvent::PressEnter { .. }) {
                app.dns_check(cx)
            }
        });
        let sub_dom = cx.subscribe_in(
            &form_domain,
            window,
            |app, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    app.dns.form_error = None;
                    cx.notify();
                }
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    app.submit_dns_form(window, cx);
                }
            },
        );
        let sub_tgt = cx.subscribe_in(
            &form_target,
            window,
            |app, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    app.dns.form_error = None;
                    cx.notify();
                }
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    app.submit_dns_form(window, cx);
                }
            },
        );

        let data = SurgePilotApp::services(cx).hosts.load_hosts();
        let mut expanded_groups = HashSet::new();
        if let Ok(ref hosts) = data {
            let local_entries: Vec<Entry> = hosts
                .entries
                .iter()
                .filter(|e| !e.remote)
                .cloned()
                .collect();
            if let Some(HostTreeItem::Group { key, .. }) = group_host_entries(&local_entries)
                .into_iter()
                .find(|item| matches!(item, HostTreeItem::Group { .. }))
            {
                expanded_groups.insert(key);
            }
            let remote_entries: Vec<Entry> =
                hosts.entries.iter().filter(|e| e.remote).cloned().collect();
            if let Some(HostTreeItem::Group { key, .. }) = group_host_entries(&remote_entries)
                .into_iter()
                .find(|item| matches!(item, HostTreeItem::Group { .. }))
            {
                expanded_groups.insert(key);
            }
        }

        (
            Self {
                data,
                staged: None,
                draft_history: Vec::new(),
                query,
                address,
                remote: false,
                fixed: false,
                selected: BTreeSet::new(),
                history: vec![],
                confirm: false,
                result: String::new(),
                checking: false,
                group_mode: true,
                expanded_groups,
                fully_expanded_groups: HashSet::new(),
                group_anim_seq: 1,
                show_latency_chart: false,
                drawer_open: false,
                drawer_mounted: false,
                drawer_slide_from_edge: true,
                drawer_unmount_seq: 0,
                drawer_seq: 1,
                drawer_mode: DnsDrawerMode::Diagnose,
                form_domain,
                form_target,
                form_section: None,
                form_fixed: false,
                form_error: None,
                form_delete_confirm: false,
                diag_seq: 0,
                diag_domain: String::new(),
                diag_source_name: None,
                diagnosis: None,
                selected_upstream_ip: None,
                draft_as_wildcard: false,
                _form_subs: vec![sub_dom, sub_tgt],
            },
            sub,
        )
    }

    pub(super) fn active_hosts(&self) -> Option<&Hosts> {
        self.staged.as_ref().or_else(|| self.data.as_ref().ok())
    }

    pub(super) fn reload_from_disk(&mut self) {
        self.data = crate::core::AppServices::live().hosts.load_hosts();
        self.staged = None;
        self.draft_history.clear();
        self.selected.clear();
        self.confirm = false;
    }

    pub(super) fn has_draft(&self) -> bool {
        match (&self.staged, &self.data) {
            (Some(s), Ok(d)) => s.text != d.text,
            _ => false,
        }
    }

    pub(super) fn draft_diff_count(&self) -> usize {
        let (Some(staged), Ok(saved)) = (&self.staged, &self.data) else {
            return 0;
        };
        let saved_map: HashMap<String, (&str, bool)> = saved
            .entries
            .iter()
            .filter(|e| !e.remote)
            .map(|e| (e.name.to_ascii_lowercase(), (e.target.as_str(), e.enabled)))
            .collect();
        let staged_map: HashMap<String, (&str, bool)> = staged
            .entries
            .iter()
            .filter(|e| !e.remote)
            .map(|e| (e.name.to_ascii_lowercase(), (e.target.as_str(), e.enabled)))
            .collect();

        let mut changes = 0usize;
        for (k, v) in &staged_map {
            if saved_map.get(k) != Some(v) {
                changes += 1;
            }
        }
        for k in saved_map.keys() {
            if !staged_map.contains_key(k) {
                changes += 1;
            }
        }
        changes
    }

    fn dirty_host_names(&self) -> HashSet<String> {
        let (Some(staged), Ok(saved)) = (&self.staged, &self.data) else {
            return HashSet::new();
        };
        let saved_map: HashMap<String, (&str, bool)> = saved
            .entries
            .iter()
            .filter(|e| !e.remote)
            .map(|e| (e.name.to_ascii_lowercase(), (e.target.as_str(), e.enabled)))
            .collect();
        staged
            .entries
            .iter()
            .filter(|e| !e.remote)
            .filter(|e| {
                saved_map.get(&e.name.to_ascii_lowercase()) != Some(&(e.target.as_str(), e.enabled))
            })
            .map(|e| e.name.to_ascii_lowercase())
            .collect()
    }
}

impl SurgePilotApp {
    pub(super) fn ensure_dns_initial_diagnosis(&mut self, cx: &mut Context<Self>) {
        if self.dns.diagnosis.is_some() || self.dns.checking || !self.dns.drawer_open {
            return;
        }
        let candidate = self
            .dns
            .active_hosts()
            .and_then(|h| {
                h.entries
                    .iter()
                    .find(|e| !e.remote && !e.protected() && e.enabled)
                    .map(|e| e.name.trim_start_matches("*.").to_string())
            })
            .unwrap_or_else(|| "github.com".to_string());
        self.dns_diagnose_domain(candidate, cx);
    }

    pub(super) fn set_dns_drawer_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if open {
            if !self.dns.drawer_mounted {
                self.dns.drawer_slide_from_edge = true;
                self.dns.drawer_mounted = true;
            }
            self.dns.drawer_open = true;
            self.dns.drawer_unmount_seq = self.dns.drawer_unmount_seq.wrapping_add(1);
            self.dns.drawer_seq = self.dns.drawer_seq.wrapping_add(1);
            if self.dns.drawer_mode == DnsDrawerMode::Diagnose {
                self.ensure_dns_initial_diagnosis(cx);
            }
            cx.notify();
        } else {
            self.dns.drawer_open = false;
            self.dns.form_delete_confirm = false;
            self.dns.drawer_unmount_seq = self.dns.drawer_unmount_seq.wrapping_add(1);
            let seq = self.dns.drawer_unmount_seq;
            cx.notify();
            let timer = cx.background_executor().timer(Duration::from_millis(320));
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |app, cx| {
                    if !app.dns.drawer_open && app.dns.drawer_unmount_seq == seq {
                        app.dns.drawer_mounted = false;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub(super) fn toggle_dns_drawer(&mut self, cx: &mut Context<Self>) {
        if !self.dns.drawer_open {
            self.dns.drawer_mode = DnsDrawerMode::Diagnose;
        }
        self.set_dns_drawer_open(!self.dns.drawer_open, cx);
    }

    pub(super) fn open_dns_create_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dns_create_drawer_in_section(None, None, window, cx);
    }

    pub(super) fn open_dns_create_drawer_in_section(
        &mut self,
        section: Option<String>,
        default_target: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dns.remote = false;
        self.dns.drawer_mode = DnsDrawerMode::Create;
        self.dns.form_section = section;
        let (is_fixed, default_addr) = match default_target {
            Some(ref t) if !t.trim().is_empty() => {
                let fixed = !t.starts_with("server:");
                (fixed, t.trim_start_matches("server:").to_string())
            }
            _ => (
                false,
                self.dns
                    .selected_upstream_ip
                    .clone()
                    .unwrap_or_else(|| "223.5.5.5".to_string()),
            ),
        };
        self.dns.form_fixed = is_fixed;
        self.dns.form_error = None;
        self.dns.form_delete_confirm = false;
        // Conveniently pre-fill domain if the user typed a domain-like filter in top search
        let q = self.dns.query.read(cx).value().trim().to_owned();
        let prefill_dom = if q.contains('.') && !q.chars().any(char::is_whitespace) {
            q
        } else {
            String::new()
        };
        self.dns.form_domain.update(cx, |inp, cx| {
            inp.set_value(prefill_dom, window, cx);
        });
        self.dns.form_target.update(cx, |inp, cx| {
            inp.set_value(default_addr, window, cx);
        });
        self.set_dns_drawer_open(true, cx);
        let h = self.dns.form_domain.read(cx).focus_handle(cx);
        window.focus(&h, cx);
    }

    pub(super) fn open_dns_edit_drawer(
        &mut self,
        entry_id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .dns
            .active_hosts()
            .and_then(|h| h.entries.iter().find(|e| e.index == entry_id && !e.remote))
            .cloned()
        else {
            return;
        };
        if entry.protected() {
            return;
        }
        let is_fixed = !entry.target.starts_with("server:");
        let addr = entry.target.trim_start_matches("server:").to_string();
        self.dns.drawer_mode = DnsDrawerMode::Edit(entry.index);
        self.dns.form_section = entry.section.clone();
        self.dns.form_fixed = is_fixed;
        self.dns.form_error = None;
        self.dns.form_delete_confirm = false;
        self.dns.form_domain.update(cx, |inp, cx| {
            inp.set_value(entry.name.clone(), window, cx);
        });
        self.dns.form_target.update(cx, |inp, cx| {
            inp.set_value(addr, window, cx);
        });
        self.set_dns_drawer_open(true, cx);
        let h = self.dns.form_target.read(cx).focus_handle(cx);
        window.focus(&h, cx);
    }

    fn stage_host_with_ids(
        &mut self,
        ids: &BTreeSet<usize>,
        edit: Edit,
        success_msg: String,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.stage_host_with_ids_in_section(ids, edit, None, success_msg, cx)
    }

    fn stage_host_with_ids_in_section(
        &mut self,
        ids: &BTreeSet<usize>,
        edit: Edit,
        section: Option<Option<&str>>,
        success_msg: String,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(base) = self.dns.active_hosts().cloned() else {
            return Err("未加载本地 Host 配置".to_string());
        };
        let prev_text = base.text.clone();
        let next = match section {
            Some(sec) => base.edit_in_section(ids, edit, sec)?,
            None => base.edit(ids, edit)?,
        };
        let preview = base.preview_with_text(next)?;
        if let Some(Some(sec)) = section {
            let local_entries: Vec<Entry> = preview
                .entries
                .iter()
                .filter(|e| !e.remote)
                .cloned()
                .collect();
            for item in group_host_entries(&local_entries) {
                if let HostTreeItem::Group { key, title, .. } = item {
                    if title == sec {
                        self.dns.expanded_groups.insert(key.clone());
                        self.dns.fully_expanded_groups.insert(key);
                    }
                }
            }
        }
        if self.dns.data.as_ref().ok().map(|d| &d.text) == Some(&preview.text) {
            self.dns.staged = None;
        } else {
            self.dns.draft_history.push(prev_text);
            if self.dns.draft_history.len() > 30 {
                self.dns.draft_history.remove(0);
            }
            self.dns.staged = Some(preview);
        }
        self.dns.confirm = false;
        self.dns.form_delete_confirm = false;
        self.set_status(success_msg, false, cx);
        Ok(())
    }

    fn submit_dns_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw_domain = self.dns.form_domain.read(cx).value().trim().to_owned();
        let raw_target = self.dns.form_target.read(cx).value().trim().to_owned();
        if raw_target.is_empty() {
            self.dns.form_error = Some(if self.dns.form_fixed {
                "请输入固定 IP 地址，例如 127.0.0.1".to_string()
            } else {
                "请输入 DNS 服务器 IP，例如 223.5.5.5".to_string()
            });
            cx.notify();
            return;
        }
        let target = if self.dns.form_fixed {
            raw_target.clone()
        } else {
            format!("server:{raw_target}")
        };
        match self.dns.drawer_mode {
            DnsDrawerMode::Create => {
                if raw_domain.is_empty() {
                    self.dns.form_error = Some("请输入完整域名，可用 *.example.com".to_string());
                    cx.notify();
                    return;
                }
                let empty = BTreeSet::new();
                let target_sec = self.dns.form_section.clone();
                match self.stage_host_with_ids_in_section(
                    &empty,
                    Edit::Set(raw_domain.clone(), target.clone()),
                    Some(target_sec.as_deref()),
                    format!("已添加本地 Host 草稿：{raw_domain} = {target} · 按 ⌘S 发布"),
                    cx,
                ) {
                    Ok(()) => {
                        self.dns.form_error = None;
                        self.dns.form_domain.update(cx, |inp, cx| {
                            inp.set_value("", window, cx);
                        });
                        self.set_dns_drawer_open(false, cx);
                    }
                    Err(e) => {
                        self.dns.form_error = Some(e);
                        cx.notify();
                    }
                }
            }
            DnsDrawerMode::Edit(entry_id) => {
                let ids = BTreeSet::from([entry_id]);
                let target_sec = self.dns.form_section.clone();
                match self.stage_host_with_ids_in_section(
                    &ids,
                    Edit::Set(String::new(), target.clone()),
                    Some(target_sec.as_deref()),
                    format!("已更新 Host 草稿：{raw_domain} = {target} · 按 ⌘S 发布"),
                    cx,
                ) {
                    Ok(()) => {
                        if let Some(new_id) = self.dns.active_hosts().and_then(|h| {
                            h.entries
                                .iter()
                                .find(|e| !e.remote && e.name.eq_ignore_ascii_case(&raw_domain))
                                .map(|e| e.index)
                        }) {
                            self.dns.drawer_mode = DnsDrawerMode::Edit(new_id);
                        }
                        self.dns.form_error = None;
                        cx.notify();
                    }
                    Err(e) => {
                        self.dns.form_error = Some(e);
                        cx.notify();
                    }
                }
            }
            DnsDrawerMode::Diagnose => {}
        }
    }

    fn dns_check(&mut self, cx: &mut Context<Self>) {
        let raw = self.dns.query.read(cx).value().trim().to_owned();
        if raw.is_empty() {
            if !self.dns.diag_domain.is_empty() {
                let d = self.dns.diag_domain.clone();
                self.dns_diagnose_domain(d, cx);
            }
            return;
        }
        self.dns_diagnose_domain(raw, cx);
    }

    pub(super) fn dns_diagnose_domain(&mut self, raw: String, cx: &mut Context<Self>) {
        let clean = match normalize_diag_domain(&raw) {
            Ok(d) => d,
            Err(e) => {
                self.dns.result = e.clone();
                self.set_status(e, true, cx);
                return;
            }
        };
        let entries: Vec<Entry> = self
            .dns
            .active_hosts()
            .map(|h| h.entries.clone())
            .unwrap_or_default();

        if !self.dns.drawer_mounted {
            self.dns.drawer_slide_from_edge = true;
            self.dns.drawer_mounted = true;
        }
        self.dns.drawer_mode = DnsDrawerMode::Diagnose;
        self.dns.drawer_open = true;
        self.dns.drawer_unmount_seq = self.dns.drawer_unmount_seq.wrapping_add(1);
        self.dns.drawer_seq = self.dns.drawer_seq.wrapping_add(1);
        self.dns.diag_seq = self.dns.diag_seq.wrapping_add(1);
        let seq = self.dns.diag_seq;
        self.dns.diag_domain = clean.clone();
        self.dns.diag_source_name = Some(raw.trim().to_ascii_lowercase());
        self.dns.checking = true;
        self.dns.result.clear();
        cx.notify();

        let q = clean.clone();
        let hosts_port = Self::services(cx).hosts;
        let task = cx
            .background_executor()
            .spawn(async move { hosts_port.diagnose_domain(&q, &entries) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.dns.diag_seq != seq {
                    return;
                }
                app.dns.checking = false;
                match res {
                    Ok(diag) => {
                        // Pick default target upstream IP: matched local DNS or fastest UDP probe
                        let matched_ip = diag
                            .host_match_target
                            .as_deref()
                            .and_then(|t| t.strip_prefix("server:"))
                            .map(str::to_string);
                        let fastest_udp = diag
                            .upstreams
                            .iter()
                            .filter(|u| u.server_ip.is_some() && u.latency_ms.is_some())
                            .min_by_key(|u| u.latency_ms.unwrap_or(u32::MAX))
                            .and_then(|u| u.server_ip.clone());
                        app.dns.selected_upstream_ip = matched_ip
                            .or(fastest_udp)
                            .or_else(|| Some("223.5.5.5".into()));
                        app.dns.draft_as_wildcard = diag
                            .host_match_name
                            .as_deref()
                            .is_some_and(|n| n.starts_with("*."));
                        app.dns.diagnosis = Some(diag);
                        app.dns.drawer_seq = app.dns.drawer_seq.wrapping_add(1);
                        cx.notify();
                    }
                    Err(e) => {
                        app.dns.result = e.clone();
                        app.set_status(e, true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn host_stage_diag_draft(&mut self, cx: &mut Context<Self>) {
        let Some(diag) = self.dns.diagnosis.clone() else {
            return;
        };
        let Some(base) = self.dns.active_hosts().cloned() else {
            self.set_status("未加载本地 Host 配置", true, cx);
            return;
        };
        let server_ip = self
            .dns
            .selected_upstream_ip
            .clone()
            .unwrap_or_else(|| "223.5.5.5".to_string());
        let domain_name = if self.dns.draft_as_wildcard {
            format!("*.{}", diag.domain)
        } else {
            diag.domain.clone()
        };
        let target = format!("server:{server_ip}");
        let prev_text = base.text.clone();
        match base
            .upsert_draft(&domain_name, &target)
            .and_then(|next| base.preview_with_text(next))
        {
            Ok(preview) => {
                if self.dns.data.as_ref().ok().map(|d| &d.text) == Some(&preview.text) {
                    self.dns.staged = None;
                    self.set_status(format!("{domain_name} 已与当前本地 Host 一致"), false, cx);
                } else {
                    self.dns.draft_history.push(prev_text);
                    if self.dns.draft_history.len() > 30 {
                        self.dns.draft_history.remove(0);
                    }
                    self.dns.staged = Some(preview);
                    self.dns.remote = false;
                    // Refresh diagnosis metadata to reflect the newly staged Host override
                    if let Some(ref mut d) = self.dns.diagnosis {
                        d.host_match_name = Some(domain_name.clone());
                        d.host_match_target = Some(target.clone());
                        d.host_match_remote = false;
                    }
                    self.set_status(
                        format!("已写入本地 Host 草稿：{domain_name} = {target}（按 ⌘S 发布生效）"),
                        false,
                        cx,
                    );
                }
            }
            Err(e) => self.set_status(e, true, cx),
        }
    }

    pub(super) fn host_discard_draft(&mut self, cx: &mut Context<Self>) {
        self.dns.staged = None;
        self.dns.draft_history.clear();
        self.dns.selected.clear();
        self.dns.confirm = false;
        self.set_status("已放弃本地 Host 草稿", false, cx);
    }

    pub(super) fn host_publish_draft(&mut self, cx: &mut Context<Self>) {
        let Some(staged) = self.dns.staged.clone() else {
            return;
        };
        self.host_commit(staged.text, false, cx);
    }

    pub(super) fn host_undo(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.dns.draft_history.pop() {
            if let Ok(saved) = &self.dns.data {
                if prev == saved.text {
                    self.dns.staged = None;
                } else if let Ok(preview) = saved.preview_with_text(prev) {
                    self.dns.staged = Some(preview);
                }
                self.dns.selected.clear();
                self.set_status("已撤销上一步 Host 草稿改动", false, cx);
                return;
            }
        }
        if let Some(old) = self.dns.history.last() {
            self.host_commit(old.clone(), true, cx)
        }
    }

    fn host_stage_edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let Some(base) = self.dns.active_hosts().cloned() else {
            return;
        };
        let prev_text = base.text.clone();
        match base
            .edit(&self.dns.selected, edit)
            .and_then(|next| base.preview_with_text(next))
        {
            Ok(preview) => {
                if self.dns.data.as_ref().ok().map(|d| &d.text) == Some(&preview.text) {
                    self.dns.staged = None;
                } else {
                    self.dns.draft_history.push(prev_text);
                    if self.dns.draft_history.len() > 30 {
                        self.dns.draft_history.remove(0);
                    }
                    self.dns.staged = Some(preview);
                }
                self.dns.selected.clear();
                self.dns.confirm = false;
                let shortcut = if cfg!(target_os = "macos") {
                    "⌘S"
                } else {
                    "Ctrl+S"
                };
                let backend = Self::services(cx).capabilities.backend_name;
                self.set_status(
                    format!("已暂存 Host 草稿 · 按 {shortcut} 备份并发布到 {backend}"),
                    false,
                    cx,
                );
            }
            Err(e) => self.set_status(e, true, cx),
        }
    }

    fn host_commit(&mut self, text: String, undo: bool, cx: &mut Context<Self>) {
        if self.busy || self.workspace.is_draft_mode || self.workspace.error.is_some() {
            self.set_status("当前不可写，请检查正式模式或等待上次操作完成", true, cx);
            return;
        }
        let Ok(old) = self.dns.data.clone() else {
            return;
        };
        self.busy = true;
        self.dns.confirm = false;
        self.set_status("正在备份与校验 Host…", false, cx);
        let backups_port = Self::services(cx).backups;
        let task = cx.background_executor().spawn(async move {
            let res = old.apply(text);
            (old.text, res, backups_port.list_backups())
        });
        cx.spawn(async move |this, cx| {
            let (before, res, backups) = task.await;
            let _ = this.update(cx, move |app, cx| {
                app.busy = false;
                app.backups = backups;
                app.backups_panel.invalidate_caches();
                match res {
                    Ok(v) => {
                        if undo {
                            app.dns.history.pop();
                        } else {
                            app.dns.history.push(before);
                            if app.dns.history.len() > 30 {
                                app.dns.history.remove(0);
                            }
                        }
                        app.dns.data = Ok(v);
                        app.dns.staged = None;
                        app.dns.draft_history.clear();
                        app.dns.selected.clear();
                        app.dns.result.clear();
                        app.set_status(
                            if undo {
                                "Host 已撤销并读回"
                            } else {
                                "Host 已应用 · 备份与校验完成"
                            },
                            false,
                            cx,
                        );
                    }
                    Err(e) => app.set_status(e, true, cx),
                }
            });
        })
        .detach();
    }

}
