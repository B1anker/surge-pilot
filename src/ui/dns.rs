use super::style::{
    Palette, animated_inspector_content, animated_panel, color_dot, spinning_icon, spring_chevron,
    spring_toggle_switch,
};
use super::*;
use crate::surge::hosts::{
    DnsDiagnosis, Edit, Entry, HostTreeItem, Hosts, diagnose_domain, group_host_entries,
    normalize_diag_domain,
};
use gpui_kit::component::chart::AreaChart;
use std::collections::{BTreeSet, HashSet};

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

        let data = Hosts::load();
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
        self.data = Hosts::load();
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
        let task = cx
            .background_executor()
            .spawn(async move { diagnose_domain(&q, &entries) });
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
                self.set_status("已暂存 Host 草稿 · 按 ⌘S 备份并发布到 Surge", false, cx);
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
        let task = cx.background_executor().spawn(async move {
            let res = old.apply(text);
            (old.text, res, list_backups())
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

    fn render_host_entry_row(
        &self,
        r: &Entry,
        indented: bool,
        dirty_names: &HashSet<String>,
        mono: &SharedString,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = r.index;
        let sel = self.dns.selected.contains(&id);
        let fixed = !r.target.starts_with("server:");
        let addr = r.target.trim_start_matches("server:").to_string();
        let locked = r.protected() || r.remote;
        let is_dirty = !r.remote && dirty_names.contains(&r.name.to_ascii_lowercase());
        let is_editing_row =
            self.dns.drawer_open && self.dns.drawer_mode == DnsDrawerMode::Edit(id);
        let is_diag_active = is_editing_row
            || (self.dns.drawer_open
                && self.dns.drawer_mode == DnsDrawerMode::Diagnose
                && !self.dns.diag_domain.is_empty()
                && match self.dns.diag_source_name.as_deref() {
                    Some(src) => r.name.eq_ignore_ascii_case(src),
                    None => r.name.eq_ignore_ascii_case(&self.dns.diag_domain),
                });

        let (tag_label, tag_color) = if !r.enabled {
            ("已停用", p.fg_muted)
        } else if r.remote {
            ("远程映射", p.info)
        } else if r.protected() {
            ("MagicDNS", p.violet)
        } else if fixed {
            ("固定 IP", p.success)
        } else {
            ("指定 DNS", p.accent)
        };

        let diag_target = r.name.clone();

        h_flex()
            .id(SharedString::from(format!("host-row-{}-{id}", r.remote)))
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .items_center()
            .pl(if indented { px(28.) } else { px(16.) })
            .pr_4()
            .py(px(7.5))
            .relative()
            .border_b_1()
            .border_color(p.border)
            .cursor_pointer()
            .when(is_diag_active || sel, |e| e.bg(p.row_selected))
            .hover(move |s| {
                s.bg(if is_diag_active || sel {
                    p.row_selected
                } else {
                    p.surface_hover
                })
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                app.dns_diagnose_domain(diag_target.clone(), cx);
            }))
            .when(is_diag_active, |e| {
                e.child(
                    div()
                        .w(px(3.))
                        .h_full()
                        .bg(p.accent)
                        .absolute()
                        .left_0()
                        .top_0(),
                )
            })
            // Tree vertical guide line for grouped child rows
            .when(indented, |e| {
                e.child(
                    div()
                        .w(px(1.))
                        .h_full()
                        .bg(p.border_strong)
                        .absolute()
                        .left(px(21.))
                        .top_0(),
                )
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .when(indented, |e| {
                        e.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(p.fg_muted.opacity(0.7))
                                .flex_shrink_0()
                                .child("↳"),
                        )
                    })
                    .when(!locked, |e| {
                        e.child(
                            div()
                                .id(SharedString::from(format!("pick-{id}")))
                                .w(px(16.))
                                .h(px(16.))
                                .rounded(px(4.5))
                                .border_1()
                                .border_color(if sel { p.accent } else { p.border_strong })
                                .bg(if sel { p.accent } else { p.surface })
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .cursor_pointer()
                                .hover(move |s| s.border_color(p.accent))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    cx.stop_propagation();
                                    if !app.dns.selected.insert(id) {
                                        app.dns.selected.remove(&id);
                                    }
                                    app.dns.confirm = false;
                                    cx.notify();
                                }))
                                .when(sel, |el| {
                                    el.child(
                                        Icon::new(IconName::Check)
                                            .size(px(10.))
                                            .text_color(p.accent_fg),
                                    )
                                }),
                        )
                    })
                    .when(locked, |e| {
                        e.child(
                            div()
                                .w(px(16.))
                                .flex()
                                .justify_center()
                                .flex_shrink_0()
                                .child(color_dot(tag_color, px(5.5))),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.5))
                            .font_weight(if is_diag_active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .truncate()
                            .text_color(if r.enabled { p.fg } else { p.fg_muted })
                            .child(r.name.clone()),
                    )
                    .when(is_dirty, |el| el.child(color_dot(p.warning, px(5.5)))),
            )
            .child(
                div().w(px(86.)).flex_shrink_0().flex().child(
                    div()
                        .text_size(px(10.5))
                        .px_2()
                        .py(px(1.5))
                        .rounded_full()
                        .bg(tag_color.opacity(if p.is_dark { 0.16 } else { 0.10 }))
                        .text_color(tag_color)
                        .font_weight(FontWeight::MEDIUM)
                        .child(tag_label),
                ),
            )
            .child(
                div()
                    .w(px(136.))
                    .flex_shrink_0()
                    .text_size(px(11.5))
                    .font_family(mono.clone())
                    .text_color(p.fg_secondary)
                    .truncate()
                    .child(addr),
            )
            .child(
                div()
                    .w(px(86.))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .when(locked, |e| {
                        e.child(
                            div()
                                .text_size(px(10.5))
                                .px_2()
                                .py(px(2.))
                                .rounded(px(5.))
                                .bg(if r.protected() {
                                    p.success.opacity(if p.is_dark { 0.14 } else { 0.10 })
                                } else {
                                    p.surface_subtle
                                })
                                .text_color(if r.protected() { p.success } else { p.fg_muted })
                                .child(if r.remote { "只读" } else { "已保护" }),
                        )
                    })
                    .when(!locked, |e| {
                        e.child(
                            div()
                                .id(SharedString::from(format!("edit-{id}")))
                                .test_support()
                                .px_2()
                                .py(px(2.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(if is_editing_row {
                                    p.accent
                                } else {
                                    p.border_strong
                                })
                                .bg(if is_editing_row {
                                    p.accent_soft
                                } else {
                                    p.surface
                                })
                                .text_size(px(11.))
                                .font_weight(if is_editing_row {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if is_editing_row {
                                    p.accent
                                } else {
                                    p.fg_secondary
                                })
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(p.accent_soft)
                                        .text_color(p.accent)
                                        .border_color(p.accent)
                                })
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    cx.stop_propagation();
                                    app.open_dns_edit_drawer(id, window, cx);
                                }))
                                .child("编辑"),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_dns_form_drawer(
        &self,
        edit_id: Option<usize>,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let d = &self.dns;
        let mono = cx.theme().mono_font_family.clone();
        let editing_entry = edit_id.and_then(|id| {
            d.active_hosts()
                .and_then(|h| h.entries.iter().find(|e| e.index == id && !e.remote))
                .cloned()
        });
        let is_edit = editing_entry.is_some();
        let raw_domain = d.form_domain.read(cx).value().trim().to_owned();
        let raw_target = d.form_target.read(cx).value().trim().to_owned();
        let display_domain = editing_entry
            .as_ref()
            .map(|e| e.name.clone())
            .unwrap_or_else(|| raw_domain.clone());

        let preview_dom = if display_domain.is_empty() {
            "*.example.com".to_string()
        } else {
            display_domain.clone()
        };
        let preview_tgt = if raw_target.is_empty() {
            if d.form_fixed {
                "127.0.0.1".to_string()
            } else {
                "server:223.5.5.5".to_string()
            }
        } else if d.form_fixed {
            raw_target.clone()
        } else {
            format!("server:{raw_target}")
        };
        let preview_line = format!("{preview_dom} = {preview_tgt}");

        let is_unchanged = editing_entry.as_ref().is_some_and(|e| {
            let cur_target = if d.form_fixed {
                raw_target.clone()
            } else {
                format!("server:{raw_target}")
            };
            e.target == cur_target && e.section == d.form_section
        });
        let available_sections = d
            .active_hosts()
            .map(Hosts::local_sections)
            .unwrap_or_default();
        let section_picker: Option<AnyElement> = if !available_sections.is_empty() {
            let mut choices: Vec<(Option<String>, String)> =
                vec![(None, "不分组（末尾）".to_string())];
            for sec in available_sections {
                choices.push((Some(sec.clone()), sec));
            }
            Some(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("所属分组"),
                    )
                    .child(h_flex().w_full().flex_wrap().gap_1p5().children(
                        choices.into_iter().enumerate().map(|(idx, (sec_opt, label))| {
                            let active = d.form_section == sec_opt;
                            let next_sec = sec_opt.clone();
                            h_flex()
                                .id(SharedString::from(format!("dns-form-sec-{idx}")))
                                .test_support()
                                .px_2()
                                .py(px(4.))
                                .rounded_lg()
                                .border_1()
                                .border_color(if active {
                                    p.accent
                                } else {
                                    p.border_strong
                                })
                                .bg(if active { p.accent_soft } else { p.canvas })
                                .items_center()
                                .gap_1()
                                .cursor_pointer()
                                .hover(move |s| s.border_color(p.accent).bg(p.accent_soft))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.dns.form_section = next_sec.clone();
                                    app.dns.form_error = None;
                                    cx.notify();
                                }))
                                .when(sec_opt.is_some(), |el| {
                                    el.child(
                                        Icon::new(IconName::Folder)
                                            .size(px(11.))
                                            .text_color(if active { p.accent } else { p.fg_muted }),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(if active { p.accent } else { p.fg_secondary })
                                        .child(label),
                                )
                        }),
                    ))
                    .into_any_element(),
            )
        } else {
            None
        };
        let has_wildcard = raw_domain.starts_with("*.");

        let header_title = if let Some(ref e) = editing_entry {
            e.name.clone()
        } else {
            "新增 Host / DNS 规则".to_string()
        };
        let header_sub = if is_edit {
            "修改该域名的指定 DNS 或固定 IP（先暂存草稿）".to_string()
        } else {
            "为指定域名配置独立 DNS 服务器或固定 IP".to_string()
        };

        let type_cards = h_flex().w_full().gap_2().children(
            [
                (false, "指定 DNS", "server:<IP> 独立解析"),
                (true, "固定 IP", "直接返回静态 IP"),
            ]
            .map(|(is_fixed, title, desc)| {
                let active = d.form_fixed == is_fixed;
                let accent_col = if is_fixed { p.success } else { p.accent };
                v_flex()
                    .id(SharedString::from(format!("dns-form-kind-{is_fixed}")))
                    .test_support()
                    .flex_1()
                    .p_2p5()
                    .gap_0p5()
                    .rounded_xl()
                    .border_1()
                    .border_color(if active { accent_col } else { p.border_strong })
                    .bg(if active {
                        accent_col.opacity(if p.is_dark { 0.16 } else { 0.08 })
                    } else {
                        p.canvas
                    })
                    .cursor_pointer()
                    .hover(move |s| s.border_color(accent_col))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.dns.form_fixed = is_fixed;
                        app.dns.form_error = None;
                        if !is_fixed && app.dns.form_target.read(cx).value().trim().is_empty() {
                            app.dns.form_target.update(cx, |inp, cx| {
                                inp.set_value("223.5.5.5", window, cx);
                            });
                        }
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(color_dot(
                                if active { accent_col } else { p.fg_muted },
                                px(6.),
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if active { accent_col } else { p.fg })
                                    .child(title),
                            ),
                    )
                    .child(div().text_size(px(10.5)).text_color(p.fg_muted).child(desc))
            }),
        );

        let quick_dns_chips: Option<AnyElement> = if !d.form_fixed {
            Some(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(p.fg_muted)
                            .child("常用公共 DNS（点选填入）"),
                    )
                    .child(
                        h_flex().w_full().flex_wrap().gap_1p5().children(
                            QUICK_PUBLIC_DNS
                                .iter()
                                .enumerate()
                                .map(|(idx, &(ip, name))| {
                                    let active = raw_target == ip;
                                    h_flex()
                                        .id(SharedString::from(format!("dns-quick-chip-{idx}")))
                                        .test_support()
                                        .px_2()
                                        .py(px(4.))
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(if active {
                                            p.accent
                                        } else {
                                            p.border_strong
                                        })
                                        .bg(if active { p.accent_soft } else { p.canvas })
                                        .items_center()
                                        .gap_1p5()
                                        .cursor_pointer()
                                        .hover(move |s| s.border_color(p.accent).bg(p.accent_soft))
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.dns.form_fixed = false;
                                            app.dns.form_error = None;
                                            app.dns.form_target.update(cx, |inp, cx| {
                                                inp.set_value(ip, window, cx);
                                            });
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .font_family(mono.clone())
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(if active { p.accent } else { p.fg })
                                                .child(ip),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.))
                                                .text_color(p.fg_muted)
                                                .child(name),
                                        )
                                }),
                        ),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        let status_card: Option<AnyElement> =
            editing_entry.as_ref().map(|entry| {
                let entry_id = entry.index;
                let enabled = entry.enabled;
                h_flex()
                    .w_full()
                    .p_3()
                    .rounded_xl()
                    .bg(p.canvas)
                    .border_1()
                    .border_color(p.border)
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child("规则状态"),
                            )
                            .child(div().text_size(px(11.)).text_color(p.fg_muted).child(
                                if enabled {
                                    "当前已启用，匹配域名时生效"
                                } else {
                                    "当前已暂停（行首注释状态）"
                                },
                            )),
                    )
                    .child(
                        spring_toggle_switch(
                            SharedString::from(format!("dns-edit-toggle-{entry_id}")),
                            enabled,
                            p.accent,
                            p,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let ids = BTreeSet::from([entry_id]);
                            let _ = app.stage_host_with_ids(
                                &ids,
                                Edit::Enable(!enabled),
                                if enabled {
                                    "已暂停该 Host 规则 · 按 ⌘S 发布".to_string()
                                } else {
                                    "已启用该 Host 规则 · 按 ⌘S 发布".to_string()
                                },
                                cx,
                            );
                        })),
                    )
                    .into_any_element()
            });

        let diag_jump_domain = editing_entry.as_ref().map(|e| e.name.clone());
        let delete_entry_id = editing_entry.as_ref().map(|e| e.index);

        v_flex()
            .id("dns-diag-drawer")
            .test_support()
            .w(px(368.))
            .h_full()
            .flex_shrink_0()
            .bg(p.surface)
            .border_l_1()
            .border_color(p.border)
            .overflow_hidden()
            // Header
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_3p5()
                    .py_3()
                    .gap_1()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        Icon::new(if is_edit {
                                            IconName::FileText
                                        } else {
                                            IconName::Plus
                                        })
                                        .size(px(14.5))
                                        .text_color(p.accent),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(header_title),
                                    ),
                            )
                            .child(
                                div()
                                    .id("dns-drawer-close")
                                    .test_support()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(p.fg_muted)
                                    .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.set_dns_drawer_open(false, cx);
                                    }))
                                    .child(Icon::new(IconName::Close).size(px(12.))),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.fg_muted)
                            .truncate()
                            .child(header_sub),
                    ),
            )
            // Scrollable Form Body
            .child(animated_inspector_content(
                SharedString::from(format!("dns-drawer-body-{}", d.drawer_seq)),
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(
                                v_flex()
                                    .w_full()
                                    .flex_shrink_0()
                                    .p_3p5()
                                    .gap_3p5()
                                    .children(status_card)
                                    // Domain Field (editable in Create mode)
                                    .when(!is_edit, |el| {
                                        el.child(
                                            v_flex()
                                                .w_full()
                                                .gap_1p5()
                                                .child(
                                                    h_flex()
                                                        .w_full()
                                                        .justify_between()
                                                        .items_center()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(p.fg)
                                                                .child("域名 / 匹配模式"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("dns-form-wildcard-toggle")
                                                                .test_support()
                                                                .px_1p5()
                                                                .py(px(1.5))
                                                                .rounded(px(5.))
                                                                .border_1()
                                                                .border_color(if has_wildcard {
                                                                    p.accent
                                                                } else {
                                                                    p.border_strong
                                                                })
                                                                .bg(if has_wildcard {
                                                                    p.accent_soft
                                                                } else {
                                                                    p.canvas
                                                                })
                                                                .text_size(px(10.))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(if has_wildcard {
                                                                    p.accent
                                                                } else {
                                                                    p.fg_muted
                                                                })
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    move |app, _, window, cx| {
                                                                        let cur = app
                                                                            .dns
                                                                            .form_domain
                                                                            .read(cx)
                                                                            .value()
                                                                            .trim()
                                                                            .to_owned();
                                                                        let next = if let Some(
                                                                            stripped,
                                                                        ) =
                                                                            cur.strip_prefix("*.")
                                                                        {
                                                                            stripped.to_string()
                                                                        } else if cur.is_empty() {
                                                                            "*.".to_string()
                                                                        } else {
                                                                            format!("*.{cur}")
                                                                        };
                                                                        app.dns.form_domain.update(
                                                                            cx,
                                                                            |inp, cx| {
                                                                                inp.set_value(
                                                                                    next, window,
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        );
                                                                        app.dns.form_error = None;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child("含子域名 *."),
                                                        ),
                                                )
                                                .child(
                                                    h_flex()
                                                        .w_full()
                                                        .h(px(34.))
                                                        .px_2p5()
                                                        .rounded_lg()
                                                        .border_1()
                                                        .border_color(p.border_strong)
                                                        .bg(p.canvas)
                                                        .items_center()
                                                        .child(
                                                            div().flex_1().child(
                                                                Input::new(&d.form_domain)
                                                                    .appearance(false),
                                                            ),
                                                        ),
                                                ),
                                        )
                                    })
                                    // Section / Group Picker (for Surge local Host comment sections)
                                    .children(section_picker)
                                    // Rule Type Cards
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child("映射类型"),
                                            )
                                            .child(type_cards),
                                    )
                                    // Target Input + Quick DNS Chips
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child(if d.form_fixed {
                                                        "目标固定 IP"
                                                    } else {
                                                        "目标 DNS 服务器 IP"
                                                    }),
                                            )
                                            .child(
                                                h_flex()
                                                    .w_full()
                                                    .h(px(34.))
                                                    .px_2p5()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(p.border_strong)
                                                    .bg(p.canvas)
                                                    .items_center()
                                                    .child(
                                                        div().flex_1().child(
                                                            Input::new(&d.form_target)
                                                                .appearance(false),
                                                        ),
                                                    ),
                                            )
                                            .children(quick_dns_chips),
                                    )
                                    // Live Surge Syntax Preview Card
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .p_2p5()
                                            .gap_1()
                                            .rounded_xl()
                                            .bg(p.accent_soft.opacity(0.65))
                                            .border_1()
                                            .border_color(p.accent.opacity(0.24))
                                            .child(
                                                div()
                                                    .text_size(px(10.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.fg_muted)
                                                    .child("写入 [Host] 草稿预览"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_family(mono.clone())
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.accent)
                                                    .truncate()
                                                    .child(preview_line),
                                            ),
                                    )
                                    // Inline Form Error Banner
                                    .when_some(d.form_error.clone(), |el, err| {
                                        el.child(
                                            h_flex()
                                                .w_full()
                                                .p_2p5()
                                                .gap_1p5()
                                                .rounded_lg()
                                                .bg(p.danger.opacity(0.10))
                                                .border_1()
                                                .border_color(p.danger.opacity(0.30))
                                                .items_center()
                                                .child(
                                                    Icon::new(IconName::CircleAlert)
                                                        .size(px(13.))
                                                        .text_color(p.danger),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .text_size(px(11.))
                                                        .text_color(p.danger)
                                                        .child(err),
                                                ),
                                        )
                                    }),
                            ),
                    )
                    // Bottom Pinned Actions
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_3p5()
                            .py_3()
                            .gap_2()
                            .border_t_1()
                            .border_color(p.border)
                            .bg(p.surface)
                            .child(
                                h_flex()
                                    .id("dns-form-submit")
                                    .test_support()
                                    .w_full()
                                    .h(px(36.))
                                    .rounded_xl()
                                    .items_center()
                                    .justify_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .when(is_edit && is_unchanged, |el| {
                                        el.bg(p.surface_subtle)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_color(p.fg_muted)
                                    })
                                    .when(!(is_edit && is_unchanged), |el| {
                                        el.bg(p.primary_bg())
                                            .text_color(p.accent_fg)
                                            .shadow(p.accent_shadows())
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(p.primary_bg_hover()))
                                            .on_click(cx.listener(|app, _, window, cx| {
                                                app.submit_dns_form(window, cx);
                                            }))
                                    })
                                    .child(Icon::new(IconName::Check).size(px(13.)))
                                    .child(if !is_edit {
                                        "添加到本地 Host 草稿"
                                    } else if is_unchanged {
                                        "表单无未保存修改"
                                    } else {
                                        "保存修改到草稿"
                                    }),
                            )
                            .when(is_edit, |el| {
                                el.child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .gap_2()
                                        .when_some(diag_jump_domain.clone(), |el, dom| {
                                            el.child(
                                                h_flex()
                                                    .id("dns-edit-run-diag")
                                                    .test_support()
                                                    .px_2p5()
                                                    .py_1p5()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(p.border_strong)
                                                    .bg(p.surface)
                                                    .items_center()
                                                    .gap_1()
                                                    .text_size(px(11.5))
                                                    .text_color(p.fg_secondary)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.bg(p.surface_hover)
                                                            .text_color(p.accent)
                                                            .border_color(p.accent)
                                                    })
                                                    .on_click(cx.listener(move |app, _, _, cx| {
                                                        app.dns_diagnose_domain(dom.clone(), cx);
                                                    }))
                                                    .child(
                                                        Icon::new(IconName::Inspector)
                                                            .size(px(12.)),
                                                    )
                                                    .child("实时诊断 DNS"),
                                            )
                                        })
                                        .when_some(delete_entry_id, |el, entry_id| {
                                            el.child(
                                                div()
                                                    .id("dns-edit-delete")
                                                    .test_support()
                                                    .px_2p5()
                                                    .py_1p5()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(if d.form_delete_confirm {
                                                        p.danger
                                                    } else {
                                                        p.danger.opacity(0.32)
                                                    })
                                                    .bg(if d.form_delete_confirm {
                                                        p.danger
                                                    } else {
                                                        p.danger.opacity(0.08)
                                                    })
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(if d.form_delete_confirm {
                                                        p.accent_fg
                                                    } else {
                                                        p.danger
                                                    })
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(move |app, _, _, cx| {
                                                        if app.dns.form_delete_confirm {
                                                            let ids = BTreeSet::from([entry_id]);
                                                            if app
                                                                .stage_host_with_ids(
                                                                    &ids,
                                                                    Edit::Remove,
                                                                    "已从本地 Host 草稿删除 · 按 ⌘S 发布"
                                                                        .to_string(),
                                                                    cx,
                                                                )
                                                                .is_ok()
                                                            {
                                                                app.set_dns_drawer_open(false, cx);
                                                            }
                                                        } else {
                                                            app.dns.form_delete_confirm = true;
                                                            cx.notify();
                                                        }
                                                    }))
                                                    .child(if d.form_delete_confirm {
                                                        "确认删除"
                                                    } else {
                                                        "删除规则"
                                                    }),
                                            )
                                        }),
                                )
                            }),
                    ),
            ))
            .into_any_element()
    }

    fn render_dns_diagnosis_drawer(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        match self.dns.drawer_mode {
            DnsDrawerMode::Create => return self.render_dns_form_drawer(None, p, cx),
            DnsDrawerMode::Edit(id) => return self.render_dns_form_drawer(Some(id), p, cx),
            DnsDrawerMode::Diagnose => {}
        }
        let d = &self.dns;
        let mono = cx.theme().mono_font_family.clone();

        let body: AnyElement = if d.checking && d.diagnosis.is_none() {
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .p_6()
                .gap_3()
                .child(spinning_icon("dns-diag-init-spin", px(22.), p.accent))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.fg)
                        .child(format!("正在诊断 {} …", d.diag_domain)),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.fg_muted)
                        .child("并发探测 Surge DNS · 阿里 DNS · 腾讯 DNS · DoH · 归属地"),
                )
                .into_any_element()
        } else if let Some(ref diag) = d.diagnosis {
            let max_lat = diag
                .upstreams
                .iter()
                .filter_map(|u| u.latency_ms)
                .max()
                .unwrap_or(100)
                .max(20) as f32;

            // Card 1: Resolved IP List
            let ip_rows: Vec<AnyElement> = if diag.resolved_ips.is_empty() {
                vec![
                    div()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .py_2()
                        .child("暂未解析到 A / AAAA 记录")
                        .into_any_element(),
                ]
            } else {
                diag.resolved_ips
                    .iter()
                    .map(|item| {
                        let lat_text = item
                            .latency_ms
                            .map(|ms| format!("{ms}ms"))
                            .unwrap_or_else(|| "—".to_string());
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .py(px(3.))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .flex_1()
                                    .child(color_dot(p.violet, px(5.5)))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_family(mono.clone())
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .flex_shrink_0()
                                            .child(item.ip.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.fg_secondary)
                                            .truncate()
                                            .child(item.location.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_family(mono.clone())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.success)
                                    .flex_shrink_0()
                                    .child(lat_text),
                            )
                            .into_any_element()
                    })
                    .collect()
            };

            let cname_hint = if diag.cname_chain.len() >= 3 {
                Some(
                    diag.cname_chain
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" → "),
                )
            } else {
                None
            };

            // Card 2: Multi-Upstream Latency Comparison
            let upstream_rows: Vec<AnyElement> = diag
                .upstreams
                .iter()
                .enumerate()
                .map(|(idx, up)| {
                    let is_selected = up.server_ip.is_some()
                        && d.selected_upstream_ip.as_deref() == up.server_ip.as_deref();
                    let selectable = up.server_ip.is_some();
                    let pick_ip = up.server_ip.clone();
                    let (bar_frac, bar_bg, lat_color, lat_label) = match up.latency_ms {
                        Some(ms) => {
                            let frac = (ms as f32 / max_lat).clamp(0.16, 1.0);
                            let (bg, col) = if ms <= 35 {
                                (
                                    linear_gradient(
                                        90.0,
                                        linear_color_stop(p.success, 0.0),
                                        linear_color_stop(p.teal, 1.0),
                                    ),
                                    p.success,
                                )
                            } else if ms <= 95 {
                                (
                                    linear_gradient(
                                        90.0,
                                        linear_color_stop(p.teal, 0.0),
                                        linear_color_stop(p.accent, 1.0),
                                    ),
                                    p.info,
                                )
                            } else {
                                (
                                    linear_gradient(
                                        90.0,
                                        linear_color_stop(p.warning, 0.0),
                                        linear_color_stop(p.violet, 1.0),
                                    ),
                                    p.warning,
                                )
                            };
                            (frac, bg, col, format!("{ms}ms"))
                        }
                        None => (
                            0.08,
                            linear_gradient(
                                90.0,
                                linear_color_stop(p.danger.opacity(0.5), 0.0),
                                linear_color_stop(p.danger.opacity(0.5), 1.0),
                            ),
                            p.danger,
                            up.error.clone().unwrap_or_else(|| "超时".to_string()),
                        ),
                    };

                    let provider_tag = match up.server_ip.as_deref() {
                        Some("223.5.5.5") => Some("阿里"),
                        Some("119.29.29.29") => Some("腾讯"),
                        Some(_) => Some("自定义"),
                        None => None,
                    };

                    h_flex()
                        .id(SharedString::from(format!("dns-up-{idx}")))
                        .test_support()
                        .w_full()
                        .px_2()
                        .py(px(5.5))
                        .rounded_lg()
                        .border_1()
                        .border_color(if is_selected {
                            p.accent.opacity(0.65)
                        } else {
                            hsla(0., 0., 0., 0.)
                        })
                        .bg(if is_selected {
                            p.accent_soft.opacity(0.75)
                        } else {
                            hsla(0., 0., 0., 0.)
                        })
                        .items_center()
                        .gap_2()
                        .when(selectable, |el| {
                            el.cursor_pointer()
                                .hover(move |s| s.bg(p.surface_hover))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if let Some(ip) = pick_ip.clone() {
                                        app.dns.selected_upstream_ip = Some(ip);
                                        cx.notify();
                                    }
                                }))
                        })
                        .child(if selectable {
                            div()
                                .w(px(14.))
                                .h(px(14.))
                                .rounded_full()
                                .border_1()
                                .border_color(if is_selected {
                                    p.accent
                                } else {
                                    p.border_strong
                                })
                                .bg(if is_selected { p.accent } else { p.surface })
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .when(is_selected, |el| {
                                    el.child(
                                        Icon::new(IconName::Check)
                                            .size(px(9.))
                                            .text_color(p.accent_fg),
                                    )
                                })
                                .into_any_element()
                        } else {
                            div()
                                .w(px(14.))
                                .h(px(14.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(color_dot(p.fg_muted.opacity(0.5), px(5.)))
                                .into_any_element()
                        })
                        .child(
                            h_flex()
                                .w(px(138.))
                                .flex_shrink_0()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_family(mono.clone())
                                        .font_weight(if is_selected {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if is_selected {
                                            p.accent
                                        } else {
                                            p.fg_secondary
                                        })
                                        .truncate()
                                        .child(if up.label == "DoH (AliDNS)" {
                                            "DoH 阿里".to_string()
                                        } else {
                                            up.label.clone()
                                        }),
                                )
                                .when_some(provider_tag, |el, tag| {
                                    el.child(
                                        div()
                                            .text_size(px(9.5))
                                            .px_1()
                                            .rounded(px(4.))
                                            .bg(if is_selected {
                                                p.accent.opacity(0.14)
                                            } else {
                                                p.surface_subtle
                                            })
                                            .text_color(if is_selected {
                                                p.accent
                                            } else {
                                                p.fg_muted
                                            })
                                            .flex_shrink_0()
                                            .child(tag),
                                    )
                                })
                                .when(!selectable, |el| {
                                    el.child(
                                        div()
                                            .text_size(px(9.5))
                                            .px_1()
                                            .rounded(px(4.))
                                            .bg(p.surface_subtle)
                                            .text_color(p.fg_muted)
                                            .flex_shrink_0()
                                            .child("仅测速"),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h(px(7.5))
                                .rounded_full()
                                .bg(p.surface_subtle)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(bar_frac))
                                        .rounded_full()
                                        .bg(bar_bg),
                                ),
                        )
                        .child(
                            div()
                                .w(px(44.))
                                .flex_shrink_0()
                                .text_right()
                                .text_size(px(11.5))
                                .font_family(mono.clone())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(lat_color)
                                .child(lat_label),
                        )
                        .into_any_element()
                })
                .collect();

            // Card 3: Rule Match Trace
            let (match_type_str, status_str, status_color) =
                match (&diag.host_match_name, &diag.host_match_target) {
                    (Some(name), Some(target)) if diag.host_match_remote => (
                        format!("远程 Host 映射 ({name})"),
                        format!("HIT · 远程映射到 {target}"),
                        p.info,
                    ),
                    (Some(name), Some(target)) if target.starts_with("server:") => (
                        format!("本地 Host 覆写 (指定 DNS · {name})"),
                        "HIT · 本地 Host 分流覆写".to_string(),
                        p.success,
                    ),
                    (Some(name), Some(_)) => (
                        format!("本地 Host 覆写 (固定 IP · {name})"),
                        "HIT · 本地固定 IP 覆写".to_string(),
                        p.success,
                    ),
                    _ => (
                        "默认 Surge DNS 策略".to_string(),
                        "MISS · 未命中本地 Host".to_string(),
                        p.fg_muted,
                    ),
                };

            let server_desc = if let Some(ref target) = diag.host_match_target {
                let srv = target.trim_start_matches("server:");
                if let Some(ms) = diag.surge_duration_ms {
                    format!("{srv} (Surge RTT {ms}ms)")
                } else {
                    srv.to_string()
                }
            } else if !diag.surge_server.is_empty() {
                if let Some(ms) = diag.surge_duration_ms {
                    format!("{} (RTT {ms}ms)", diag.surge_server)
                } else {
                    diag.surge_server.clone()
                }
            } else {
                "系统默认上游".to_string()
            };

            let surge_route_desc = diag.surge_rule.as_ref().map(|r| {
                let rule_part = if !r.ruleset_name.is_empty() {
                    format!("规则集 {}", r.ruleset_name)
                } else if !r.matched_rule.is_empty() {
                    r.matched_rule.clone()
                } else {
                    r.policy_group.clone()
                };
                let pg = r.policy_group.trim();
                let fin = r.final_node.trim();
                let same_node = fin.is_empty()
                    || fin.eq_ignore_ascii_case(pg)
                    || fin
                        .to_ascii_uppercase()
                        .starts_with(&pg.to_ascii_uppercase());
                if !same_node && !pg.is_empty() {
                    format!("{rule_part} → {pg} ({fin})")
                } else if !pg.is_empty() {
                    format!("{rule_part} → {pg}")
                } else {
                    rule_part
                }
            });

            let ttl_desc = diag
                .ttl_secs
                .map(|s| format!("{s}s（来自 DNS 缓存）"))
                .unwrap_or_else(|| "—".to_string());

            let trace_row = |label: &'static str, val: String, val_color: Hsla, is_mono: bool| {
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_start()
                    .gap_3()
                    .py(px(2.5))
                    .child(
                        div()
                            .w(px(74.))
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(p.fg_muted)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_right()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .when(is_mono, |el| el.font_family(mono.clone()))
                            .text_color(val_color)
                            .truncate()
                            .child(val),
                    )
            };

            let chosen_ip = d
                .selected_upstream_ip
                .clone()
                .unwrap_or_else(|| "223.5.5.5".to_string());
            let draft_domain_preview = if d.draft_as_wildcard {
                format!("*.{}", diag.domain)
            } else {
                diag.domain.clone()
            };

            v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .justify_between()
                .child(
                    div()
                        .id("dns-drawer-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scrollbar()
                        .child(
                            v_flex()
                                .w_full()
                                .p_3p5()
                                .gap_3()
                                // Card 1: Resolved IP List
                                .child(
                                    v_flex()
                                        .w_full()
                                        .p_3()
                                        .gap_1p5()
                                        .rounded_xl()
                                        .bg(p.canvas)
                                        .border_1()
                                        .border_color(p.border)
                                        .child(
                                            h_flex()
                                                .justify_between()
                                                .items_center()
                                                .pb_1()
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.fg)
                                                        .child("解析结果 IP 列表"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .text_color(p.fg_muted)
                                                        .child(format!(
                                                            "{} 条记录",
                                                            diag.resolved_ips.len()
                                                        )),
                                                ),
                                        )
                                        .children(ip_rows)
                                        .when_some(cname_hint, |el, path| {
                                            el.child(
                                                div()
                                                    .pt_1p5()
                                                    .mt_1()
                                                    .border_t_1()
                                                    .border_color(p.border)
                                                    .text_size(px(10.))
                                                    .font_family(mono.clone())
                                                    .text_color(p.fg_muted)
                                                    .truncate()
                                                    .child(format!("CNAME: {path}")),
                                            )
                                        }),
                                )
                                // Card 2: Multi-Upstream Latency Comparison
                                .child(
                                    v_flex()
                                        .w_full()
                                        .p_3()
                                        .gap_1()
                                        .rounded_xl()
                                        .bg(p.canvas)
                                        .border_1()
                                        .border_color(p.border)
                                        .child(
                                            h_flex()
                                                .justify_between()
                                                .items_center()
                                                .pb_1()
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.fg)
                                                        .child("上游 DNS 延迟对比"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.))
                                                        .text_color(p.fg_muted)
                                                        .child("点选下方上游作为草稿目标"),
                                                ),
                                        )
                                        .children(upstream_rows),
                                )
                                // Card 3: Rule Match Trace
                                .child({
                                    let matched_local_id = if !diag.host_match_remote {
                                        diag.host_match_name.as_deref().and_then(|name| {
                                            d.active_hosts().and_then(|h| {
                                                h.entries
                                                    .iter()
                                                    .find(|e| {
                                                        !e.remote
                                                            && !e.protected()
                                                            && e.name.eq_ignore_ascii_case(name)
                                                    })
                                                    .map(|e| e.index)
                                            })
                                        })
                                    } else {
                                        None
                                    };
                                    v_flex()
                                        .w_full()
                                        .p_3()
                                        .gap_1()
                                        .rounded_xl()
                                        .bg(p.canvas)
                                        .border_1()
                                        .border_color(p.border)
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .justify_between()
                                                .items_center()
                                                .pb_1()
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.fg)
                                                        .child("匹配规则追踪"),
                                                )
                                                .when_some(matched_local_id, |el, eid| {
                                                    el.child(
                                                        div()
                                                            .id("dns-diag-edit-matched")
                                                            .test_support()
                                                            .px_2()
                                                            .py(px(1.5))
                                                            .rounded_md()
                                                            .bg(p.accent_soft)
                                                            .text_size(px(10.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(p.accent)
                                                            .cursor_pointer()
                                                            .hover(move |s| {
                                                                s.bg(p.accent.opacity(0.22))
                                                            })
                                                            .on_click(cx.listener(
                                                                move |app, _, window, cx| {
                                                                    app.open_dns_edit_drawer(
                                                                        eid, window, cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child("编辑此规则"),
                                                    )
                                                }),
                                        )
                                        .child(trace_row(
                                            "查询域名",
                                            diag.domain.clone(),
                                            p.fg,
                                            true,
                                        ))
                                        .child(trace_row(
                                            "匹配类型",
                                            match_type_str,
                                            p.fg_secondary,
                                            false,
                                        ))
                                        .child(trace_row(
                                            "目标服务器",
                                            server_desc,
                                            p.fg_secondary,
                                            true,
                                        ))
                                        .when_some(surge_route_desc, |el, route| {
                                            el.child(trace_row(
                                                "Surge 路由",
                                                route,
                                                p.accent,
                                                false,
                                            ))
                                        })
                                        .child(trace_row(
                                            "解析状态",
                                            status_str,
                                            status_color,
                                            false,
                                        ))
                                        .child(trace_row(
                                            "缓存 TTL",
                                            ttl_desc,
                                            p.fg_secondary,
                                            true,
                                        ))
                                }),
                        ),
                )
                // Bottom Pinned CTA: Write to Local Host Draft (shows chosen upstream explicitly!)
                .child(
                    v_flex()
                        .w_full()
                        .flex_shrink_0()
                        .px_3p5()
                        .py_3()
                        .gap_2()
                        .border_t_1()
                        .border_color(p.border)
                        .bg(p.surface)
                        .child(
                            h_flex()
                                .w_full()
                                .px_2p5()
                                .py_1p5()
                                .rounded_lg()
                                .bg(p.accent_soft.opacity(0.65))
                                .border_1()
                                .border_color(p.accent.opacity(0.25))
                                .justify_between()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(11.))
                                        .font_family(mono.clone())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.accent)
                                        .truncate()
                                        .child(format!(
                                            "{draft_domain_preview} = server:{chosen_ip}"
                                        )),
                                )
                                .child(
                                    div()
                                        .id("dns-draft-wildcard")
                                        .test_support()
                                        .px_1p5()
                                        .py(px(1.5))
                                        .rounded(px(5.))
                                        .border_1()
                                        .border_color(if d.draft_as_wildcard {
                                            p.accent
                                        } else {
                                            p.border_strong
                                        })
                                        .bg(if d.draft_as_wildcard {
                                            p.surface
                                        } else {
                                            p.canvas
                                        })
                                        .text_size(px(10.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if d.draft_as_wildcard {
                                            p.accent
                                        } else {
                                            p.fg_muted
                                        })
                                        .flex_shrink_0()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.dns.draft_as_wildcard = !app.dns.draft_as_wildcard;
                                            cx.notify();
                                        }))
                                        .child("含子域名 *."),
                                ),
                        )
                        .child(
                            h_flex()
                                .id("dns-write-host-draft")
                                .test_support()
                                .w_full()
                                .h(px(36.))
                                .rounded_xl()
                                .bg(p.primary_bg())
                                .text_color(p.accent_fg)
                                .shadow(p.accent_shadows())
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.primary_bg_hover()))
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.host_stage_diag_draft(cx);
                                }))
                                .child(
                                    Icon::new(IconName::FileText)
                                        .size(px(13.))
                                        .text_color(p.accent_fg),
                                )
                                .child(format!("用 {chosen_ip} 写入本地草稿")),
                        ),
                )
                .into_any_element()
        } else {
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .p_6()
                .gap_2()
                .child(
                    div()
                        .w(px(40.))
                        .h(px(40.))
                        .rounded_xl()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::Inspector)
                                .size(px(18.))
                                .text_color(p.fg_muted),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.fg)
                        .child("点击任意 Host 行或输入域名回车"),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.fg_muted)
                        .child("即时查看 IP 归属地、上游 DNS 延迟对比与 Surge 命中链路"),
                )
                .into_any_element()
        };

        let subtitle = if d.checking {
            format!("正在实时探测 {} …", d.diag_domain)
        } else if let Some(ref diag) = d.diagnosis {
            let suffix = if diag.host_match_name.is_some() {
                if diag.host_match_remote {
                    "远程 Host 映射"
                } else {
                    "本地 Host 覆写生效"
                }
            } else {
                "默认 Surge DNS 解析"
            };
            format!("当前选中: {} · A / AAAA 查询 · {}", diag.domain, suffix)
        } else {
            "支持多上游测速、IP 归属地与 Surge 规则追踪".to_string()
        };

        let re_diag_domain = d.diag_domain.clone();

        v_flex()
            .id("dns-diag-drawer")
            .test_support()
            .w(px(368.))
            .h_full()
            .flex_shrink_0()
            .bg(p.surface)
            .border_l_1()
            .border_color(p.border)
            .overflow_hidden()
            // Drawer Header
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_3p5()
                    .py_3()
                    .gap_1()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(if d.checking {
                                        spinning_icon("dns-hdr-spin", px(14.), p.accent)
                                            .into_any_element()
                                    } else {
                                        Icon::new(IconName::Inspector)
                                            .size(px(14.5))
                                            .text_color(p.accent)
                                            .into_any_element()
                                    })
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child("DNS 实时解析与命中诊断"),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .when(!re_diag_domain.is_empty(), |el| {
                                        let dom = re_diag_domain.clone();
                                        el.child(
                                            div()
                                                .id("dns-drawer-refresh")
                                                .test_support()
                                                .w(px(24.))
                                                .h(px(24.))
                                                .rounded_md()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .text_color(p.fg_muted)
                                                .hover(move |s| {
                                                    s.bg(p.surface_hover).text_color(p.fg)
                                                })
                                                .on_click(cx.listener(move |app, _, _, cx| {
                                                    app.dns_diagnose_domain(dom.clone(), cx);
                                                }))
                                                .child(
                                                    Icon::new(IconName::RefreshCw).size(px(12.)),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("dns-drawer-close")
                                            .test_support()
                                            .w(px(24.))
                                            .h(px(24.))
                                            .rounded_md()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .text_color(p.fg_muted)
                                            .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.set_dns_drawer_open(false, cx);
                                            }))
                                            .child(Icon::new(IconName::Close).size(px(12.))),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.fg_muted)
                            .truncate()
                            .child(subtitle),
                    ),
            )
            // Drawer Content with smooth entrance transition
            .child(animated_inspector_content(
                SharedString::from(format!("dns-drawer-body-{}", d.drawer_seq)),
                v_flex().flex_1().min_h_0().w_full().child(body),
            ))
            .into_any_element()
    }

    pub(super) fn render_dns(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let mono = cx.theme().mono_font_family.clone();
        let pill_btn = move |id: String, label: String, on: bool| {
            div()
                .id(SharedString::from(id))
                .cursor_pointer()
                .text_xs()
                .font_weight(if on {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .px_2p5()
                .py_1()
                .rounded_lg()
                .border_1()
                .border_color(if on { p.accent } else { p.border_strong })
                .bg(if on { p.accent_soft } else { p.surface })
                .text_color(if on { p.accent } else { p.fg_secondary })
                .hover(move |s| {
                    s.bg(if on {
                        p.accent.opacity(0.18)
                    } else {
                        p.surface_hover
                    })
                    .text_color(if on { p.accent } else { p.fg })
                    .border_color(p.accent)
                })
                .child(label)
        };

        let d = &self.dns;
        let active_hosts = d.active_hosts();
        let items = active_hosts
            .map(|v| v.entries.as_slice())
            .unwrap_or_default();
        let local_count = items.iter().filter(|r| !r.remote).count();
        let remote_count = items.len().saturating_sub(local_count);
        let q = d.query.read(cx).value().trim().to_lowercase();
        let filtered: Vec<Entry> = items
            .iter()
            .filter(|r| {
                r.remote == d.remote
                    && (q.is_empty()
                        || r.name.to_lowercase().contains(&q)
                        || r.name
                            .strip_prefix("*.")
                            .is_some_and(|suffix| q.ends_with(&format!(".{suffix}")))
                        || r.target.to_lowercase().contains(&q)
                        || r.section
                            .as_deref()
                            .is_some_and(|s| s.to_lowercase().contains(&q)))
            })
            .cloned()
            .collect();

        let ids: BTreeSet<_> = filtered
            .iter()
            .filter(|e| !e.remote && !e.protected())
            .map(|e| e.index)
            .collect();
        let n = d.selected.len();
        let dirty_names = d.dirty_host_names();
        let tree_items = if d.group_mode {
            group_host_entries(&filtered)
        } else {
            filtered.iter().cloned().map(HostTreeItem::Single).collect()
        };

        let all_group_keys: Vec<String> = tree_items
            .iter()
            .filter_map(|item| match item {
                HostTreeItem::Group { key, .. } => Some(key.clone()),
                HostTreeItem::Single(_) => None,
            })
            .collect();
        let all_expanded = !all_group_keys.is_empty()
            && all_group_keys.iter().all(|k| d.expanded_groups.contains(k));

        let rows: Vec<AnyElement> = if tree_items.is_empty() {
            vec![
                v_flex()
                    .w_full()
                    .py_12()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(40.))
                            .h(px(40.))
                            .rounded_full()
                            .bg(p.surface_subtle)
                            .border_1()
                            .border_color(p.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::HardDrive)
                                    .size(px(18.))
                                    .text_color(p.fg_muted),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg)
                            .child("没有匹配的 Host 记录"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child("在顶部搜索框按回车可直接右侧诊断该域名，或填写目标 DNS 后添加"),
                    )
                    .into_any_element(),
            ]
        } else {
            let mut elements: Vec<AnyElement> = Vec::new();
            for (g_idx, item) in tree_items.into_iter().enumerate() {
                match item {
                    HostTreeItem::Single(entry) => {
                        elements.push(self.render_host_entry_row(
                            &entry,
                            false,
                            &dirty_names,
                            &mono,
                            p,
                            cx,
                        ));
                    }
                    HostTreeItem::Group {
                        key,
                        title,
                        target,
                        entries,
                    } => {
                        let count = entries.len();
                        let is_searching = !q.is_empty();
                        let is_expanded = is_searching || d.expanded_groups.contains(&key);
                        let is_fully_expanded =
                            is_searching || d.fully_expanded_groups.contains(&key);
                        let addr = target.trim_start_matches("server:").to_string();
                        let is_remote_group = entries.first().is_some_and(|e| e.remote);
                        let fixed = !target.starts_with("server:");
                        let (tag_label, tag_color) = if is_remote_group {
                            ("远程映射", p.info)
                        } else if fixed {
                            ("固定 IP", p.success)
                        } else {
                            ("指定 DNS", p.accent)
                        };

                        let editable_ids: Vec<usize> = entries
                            .iter()
                            .filter(|e| !e.remote && !e.protected())
                            .map(|e| e.index)
                            .collect();
                        let group_all_selected = !editable_ids.is_empty()
                            && editable_ids.iter().all(|id| d.selected.contains(id));

                        let key_toggle = key.clone();
                        let key_btn = key.clone();
                        let key_more = key.clone();
                        let add_sec_title = title.clone();
                        let add_sec_target = target.clone();

                        let mut child_rows: Vec<AnyElement> = Vec::new();
                        if is_expanded {
                            let visible_limit = if is_fully_expanded {
                                entries.len()
                            } else {
                                GROUP_PREVIEW_LIMIT.min(entries.len())
                            };
                            for child in entries.iter().take(visible_limit) {
                                child_rows.push(self.render_host_entry_row(
                                    child,
                                    true,
                                    &dirty_names,
                                    &mono,
                                    p,
                                    cx,
                                ));
                            }
                            let hidden = entries.len().saturating_sub(visible_limit);
                            if hidden > 0 {
                                child_rows.push(
                                    h_flex()
                                        .id(SharedString::from(format!("grp-more-{g_idx}")))
                                        .test_support()
                                        .w_full()
                                        .flex_shrink_0()
                                        .pl(px(30.))
                                        .pr_4()
                                        .py(px(7.))
                                        .gap_1p5()
                                        .items_center()
                                        .relative()
                                        .border_b_1()
                                        .border_color(p.border)
                                        .bg(p.surface)
                                        .text_size(px(11.5))
                                        .text_color(p.fg_muted)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(p.surface_hover).text_color(p.accent))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.dns.fully_expanded_groups.insert(key_more.clone());
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .w(px(1.))
                                                .h_full()
                                                .bg(p.border_strong)
                                                .absolute()
                                                .left(px(21.))
                                                .top_0(),
                                        )
                                        .child(
                                            Icon::new(IconName::Plus)
                                                .size(px(11.5))
                                                .text_color(p.accent),
                                        )
                                        .child(format!("还有 {hidden} 个域名已折叠，点击展开全部…"))
                                        .into_any_element(),
                                );
                            }
                        }

                        elements.push(
                            v_flex()
                                .w_full()
                                .flex_shrink_0()
                                // Collapsible Group Header Row
                                .child(
                                    h_flex()
                                        .id(SharedString::from(format!("host-grp-{g_idx}")))
                                        .test_support()
                                        .w_full()
                                        .flex_shrink_0()
                                        .gap_3()
                                        .items_center()
                                        .px_4()
                                        .py(px(8.5))
                                        .border_b_1()
                                        .border_color(p.border)
                                        .bg(if is_expanded {
                                            p.surface_subtle.opacity(if p.is_dark {
                                                0.8
                                            } else {
                                                0.65
                                            })
                                        } else {
                                            p.surface
                                        })
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(p.surface_hover))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            if !app.dns.expanded_groups.remove(&key_toggle) {
                                                app.dns.expanded_groups.insert(key_toggle.clone());
                                            }
                                            app.dns.group_anim_seq =
                                                app.dns.group_anim_seq.wrapping_add(1);
                                            cx.notify();
                                        }))
                                        .child(
                                            h_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .items_center()
                                                .gap_2()
                                                .child(spring_chevron(
                                                    SharedString::from(format!(
                                                        "host-chev-{g_idx}"
                                                    )),
                                                    is_expanded,
                                                    px(12.5),
                                                    p.fg_muted,
                                                ))
                                                .when(!is_remote_group, |el| {
                                                    let grp_ids = editable_ids.clone();
                                                    el.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "grp-sel-{g_idx}"
                                                            )))
                                                            .w(px(16.))
                                                            .h(px(16.))
                                                            .rounded(px(4.5))
                                                            .border_1()
                                                            .border_color(if group_all_selected {
                                                                p.accent
                                                            } else {
                                                                p.border_strong
                                                            })
                                                            .bg(if group_all_selected {
                                                                p.accent
                                                            } else {
                                                                p.surface
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .flex_shrink_0()
                                                            .cursor_pointer()
                                                            .hover(move |s| {
                                                                s.border_color(p.accent)
                                                            })
                                                            .on_click(cx.listener(
                                                                move |app, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    if group_all_selected {
                                                                        for id in &grp_ids {
                                                                            app.dns
                                                                                .selected
                                                                                .remove(id);
                                                                        }
                                                                    } else {
                                                                        for id in &grp_ids {
                                                                            app.dns
                                                                                .selected
                                                                                .insert(*id);
                                                                        }
                                                                    }
                                                                    app.dns.confirm = false;
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .when(group_all_selected, |c| {
                                                                c.child(
                                                                    Icon::new(IconName::Check)
                                                                        .size(px(10.))
                                                                        .text_color(p.accent_fg),
                                                                )
                                                            }),
                                                    )
                                                })
                                                .child(
                                                    Icon::new(if is_expanded {
                                                        IconName::FolderOpen
                                                    } else {
                                                        IconName::Folder
                                                    })
                                                    .size(px(14.))
                                                    .text_color(p.accent),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.fg)
                                                        .truncate()
                                                        .child(title),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .font_family(mono.clone())
                                                        .px_1p5()
                                                        .py(px(0.5))
                                                        .rounded_full()
                                                        .bg(p.surface)
                                                        .border_1()
                                                        .border_color(p.border)
                                                        .text_color(p.fg_muted)
                                                        .flex_shrink_0()
                                                        .child(format!("{count}")),
                                                ),
                                        )
                                        .child(
                                            div().w(px(86.)).flex_shrink_0().flex().child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .px_2()
                                                    .py(px(1.5))
                                                    .rounded_full()
                                                    .bg(tag_color.opacity(if p.is_dark {
                                                        0.16
                                                    } else {
                                                        0.10
                                                    }))
                                                    .text_color(tag_color)
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(tag_label),
                                            ),
                                        )
                                        .child(
                                            div()
                                                .w(px(136.))
                                                .flex_shrink_0()
                                                .text_size(px(11.5))
                                                .font_family(mono.clone())
                                                .text_color(p.fg_secondary)
                                                .truncate()
                                                .child(addr),
                                        )
                                        .child(
                                            h_flex()
                                                .w(px(86.))
                                                .flex_shrink_0()
                                                .items_center()
                                                .justify_end()
                                                .gap_1()
                                                .when(!is_remote_group, |el| {
                                                    let sec_title = add_sec_title.clone();
                                                    let sec_target = add_sec_target.clone();
                                                    el.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "grp-add-{g_idx}"
                                                            )))
                                                            .test_support()
                                                            .w(px(22.))
                                                            .h(px(22.))
                                                            .rounded(px(6.))
                                                            .bg(p.surface)
                                                            .border_1()
                                                            .border_color(p.border)
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .text_color(p.fg_muted)
                                                            .cursor_pointer()
                                                            .hover(move |s| {
                                                                s.text_color(p.accent)
                                                                    .border_color(p.accent)
                                                                    .bg(p.accent_soft)
                                                            })
                                                            .on_click(cx.listener(
                                                                move |app, _, window, cx| {
                                                                    cx.stop_propagation();
                                                                    app.open_dns_create_drawer_in_section(
                                                                        Some(sec_title.clone()),
                                                                        Some(sec_target.clone()),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(
                                                                Icon::new(IconName::Plus)
                                                                    .size(px(11.)),
                                                            ),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "grp-toggle-btn-{g_idx}"
                                                        )))
                                                        .px_2()
                                                        .py(px(2.))
                                                        .rounded(px(6.))
                                                        .bg(p.surface)
                                                        .border_1()
                                                        .border_color(p.border)
                                                        .text_size(px(10.5))
                                                        .text_color(p.fg_muted)
                                                        .cursor_pointer()
                                                        .hover(move |s| {
                                                            s.text_color(p.fg)
                                                                .border_color(p.accent)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |app, _, _, cx| {
                                                                cx.stop_propagation();
                                                                if !app
                                                                    .dns
                                                                    .expanded_groups
                                                                    .remove(&key_btn)
                                                                {
                                                                    app.dns
                                                                        .expanded_groups
                                                                        .insert(key_btn.clone());
                                                                }
                                                                app.dns.group_anim_seq = app
                                                                    .dns
                                                                    .group_anim_seq
                                                                    .wrapping_add(1);
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(if is_expanded {
                                                            "收起".to_string()
                                                        } else {
                                                            format!("展开({count})")
                                                        }),
                                                ),
                                        ),
                                )
                                // Animated Expanded Child Entries
                                .when(is_expanded && !child_rows.is_empty(), |el| {
                                    el.child(animated_panel(
                                        SharedString::from(format!(
                                            "host-grp-body-{g_idx}-{}",
                                            d.group_anim_seq
                                        )),
                                        v_flex().w_full().children(child_rows),
                                    ))
                                })
                                .into_any_element(),
                        );
                    }
                }
            }
            elements
        };

        let diag_drawer = if d.drawer_mounted {
            let spring = SpringAnimation::new(SpringConfig::new(420.0, 34.0, 1.0))
                .to(if d.drawer_open { px(0.) } else { px(-368.) })
                .from(if d.drawer_slide_from_edge {
                    px(-368.)
                } else {
                    px(0.)
                })
                .with_epsilon(0.5);
            Some(
                div()
                    .id("dns-diag-drawer-shell")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(px(368.))
                    .overflow_hidden()
                    .border_l_1()
                    .border_color(p.border_strong)
                    .shadow(p.floating_shadows())
                    .when(d.drawer_open, |el| {
                        el.occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                            .on_scroll(|_, _, cx| cx.stop_propagation())
                    })
                    .child(self.render_dns_diagnosis_drawer(p, cx))
                    .with_spring("dns-drawer-slide-spring", spring, |el, right| {
                        el.right(right)
                    })
                    .into_any_element(),
            )
        } else {
            None
        };

        let all_keys_for_toggle = all_group_keys.clone();
        let median_pill = self.dns_latency.as_ref().map(|r| r.median_ms);

        v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            // Left Master Host Tree Pane (never shifts or reflows — right drawer overlays cleanly on top)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .bg(p.surface)
                    // 1. Top Tabs & DNS Action Bar
                    .child(
                        h_flex()
                            .w_full()
                            .h(px(42.))
                            .flex_shrink_0()
                            .px_4()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                h_flex()
                                    .h_full()
                                    .items_center()
                                    .gap_1()
                                    .children([false, true].map(|remote| {
                                        let active = remote == d.remote;
                                        let cnt = if remote { remote_count } else { local_count };
                                        h_flex()
                                            .id(SharedString::from(format!("scope-{remote}")))
                                            .test_support()
                                            .h_full()
                                            .px_2p5()
                                            .items_center()
                                            .gap_1p5()
                                            .relative()
                                            .cursor_pointer()
                                            .text_size(px(12.5))
                                            .font_weight(if active {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::MEDIUM
                                            })
                                            .text_color(if active { p.fg } else { p.fg_muted })
                                            .hover(move |s| s.text_color(p.fg))
                                            .on_click(cx.listener(move |app, _, window, cx| {
                                                app.dns.remote = remote;
                                                app.dns.confirm = false;
                                                app.dns.selected.clear();
                                                app.dns
                                                    .query
                                                    .update(cx, |v, cx| v.set_value("", window, cx));
                                                cx.notify()
                                            }))
                                            .child(if remote { "远程 Host" } else { "本地 Host" })
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .px_1p5()
                                                    .py(px(0.5))
                                                    .rounded_full()
                                                    .bg(if active {
                                                        p.accent_soft
                                                    } else {
                                                        p.surface_subtle
                                                    })
                                                    .text_color(if active {
                                                        p.accent
                                                    } else {
                                                        p.fg_muted
                                                    })
                                                    .child(cnt.to_string()),
                                            )
                                            .when(active, |el| {
                                                el.child(
                                                    div()
                                                        .h(px(2.))
                                                        .rounded_full()
                                                        .bg(p.accent)
                                                        .absolute()
                                                        .bottom_0()
                                                        .left_2()
                                                        .right_2(),
                                                )
                                            })
                                    })),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .flex_shrink_0()
                                    .when_some(median_pill, |el, med| {
                                        let on = d.show_latency_chart;
                                        el.child(
                                            h_flex()
                                                .id("dns-toggle-chart")
                                                .test_support()
                                                .px_2()
                                                .py_1()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(if on {
                                                    p.info
                                                } else {
                                                    p.border_strong
                                                })
                                                .bg(if on {
                                                    p.info.opacity(if p.is_dark {
                                                        0.16
                                                    } else {
                                                        0.10
                                                    })
                                                } else {
                                                    p.surface
                                                })
                                                .items_center()
                                                .gap_1()
                                                .text_size(px(11.))
                                                .font_family(mono.clone())
                                                .text_color(if on { p.info } else { p.fg_secondary })
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(p.surface_hover).border_color(p.info)
                                                })
                                                .on_click(cx.listener(|app, _, _, cx| {
                                                    app.dns.show_latency_chart =
                                                        !app.dns.show_latency_chart;
                                                    cx.notify();
                                                }))
                                                .child(color_dot(p.info, px(5.)))
                                                .child(format!("{med}ms")),
                                        )
                                    })
                                    .child(
                                        h_flex()
                                            .id("lookup")
                                            .test_support()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_lg()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .items_center()
                                            .gap_1()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg)
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.bg(p.surface_hover).border_color(p.accent)
                                            })
                                            .on_click(cx.listener(|app, _, _, cx| app.dns_check(cx)))
                                            .when(d.checking, |el| {
                                                el.child(spinning_icon(
                                                    "dns-spin",
                                                    px(11.5),
                                                    p.accent,
                                                ))
                                            })
                                            .child("DNS 解析 ↵"),
                                    )
                                    .child(
                                        pill_btn("reload-host".into(), "重新读取".into(), false)
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                if app.busy {
                                                    return;
                                                }
                                                let next = Hosts::load();
                                                if next.as_ref().ok().map(|v| &v.text)
                                                    != app.dns.data.as_ref().ok().map(|v| &v.text)
                                                {
                                                    app.dns.history.clear()
                                                }
                                                app.dns.data = next;
                                                app.dns.staged = None;
                                                app.dns.draft_history.clear();
                                                app.dns.selected.clear();
                                                app.dns.confirm = false;
                                                app.refresh_dns_latency(cx);
                                                if let Err(e) = &app.dns.data {
                                                    app.set_status(e.clone(), true, cx)
                                                } else {
                                                    app.set_status(
                                                        "已重新读取 Surge Host 与 DNS 延迟记录",
                                                        false,
                                                        cx,
                                                    )
                                                }
                                            })),
                                    )
                                    .when(!d.remote && active_hosts.is_some(), |el| {
                                        el.child(
                                            h_flex()
                                                .id("host-save")
                                                .test_support()
                                                .px_2p5()
                                                .py_1()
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
                                                .on_click(cx.listener(|app, _, window, cx| {
                                                    app.open_dns_create_drawer(window, cx);
                                                }))
                                                .child(Icon::new(IconName::Plus).size(px(12.)))
                                                .child("新增规则"),
                                        )
                                    }),
                            ),
                    )
                    // 2. On-Demand Collapsible DNS Latency Trend Chart (AreaChart)
                    .when(d.show_latency_chart, |el| {
                        el.when_some(self.dns_latency.as_ref(), |el, report| {
                            let points: Vec<DnsLatencyPoint> = report
                                .samples_ms
                                .iter()
                                .enumerate()
                                .map(|(i, &ms)| DnsLatencyPoint {
                                    index: i + 1,
                                    label: SharedString::from(format!("#{}", i + 1)),
                                    ms,
                                })
                                .collect();
                            let stroke_col = p.info;
                            let fill_top = if p.is_dark { 0.30 } else { 0.22 };
                            let max_col = if report.max_ms >= 380 {
                                p.warning
                            } else {
                                p.info
                            };
                            let median_ms = report.median_ms;
                            el.child(animated_panel(
                                "dns-lat-chart-panel",
                                v_flex()
                                    .w_full()
                                    .flex_shrink_0()
                                    .px_4()
                                    .py_2p5()
                                    .gap_2()
                                    .bg(p.canvas)
                                    .border_b_1()
                                    .border_color(p.border)
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .justify_between()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(p.fg)
                                                            .child("DNS 解析耗时趋势"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(p.fg_muted)
                                                            .child(format!(
                                                                "最近 {} 次 · 虚线为中位数",
                                                                points.len()
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .font_family(mono.clone())
                                                    .text_size(px(10.5))
                                                    .children(
                                                        [
                                                            ("最低", report.min_ms, p.success),
                                                            ("中位", report.median_ms, p.accent),
                                                            ("平均", report.avg_ms, p.fg_secondary),
                                                            ("最高", report.max_ms, max_col),
                                                        ]
                                                        .map(|(lbl, val, col)| {
                                                            h_flex()
                                                                .px_1p5()
                                                                .py(px(1.))
                                                                .rounded_full()
                                                                .bg(col.opacity(if p.is_dark {
                                                                    0.15
                                                                } else {
                                                                    0.10
                                                                }))
                                                                .items_center()
                                                                .gap_1()
                                                                .child(
                                                                    div()
                                                                        .text_color(p.fg_muted)
                                                                        .child(lbl),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .font_weight(
                                                                            FontWeight::SEMIBOLD,
                                                                        )
                                                                        .text_color(col)
                                                                        .child(format!("{val}ms")),
                                                                )
                                                        }),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(104.))
                                            .rounded_lg()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border)
                                            .px_2()
                                            .py_1p5()
                                            .child(
                                                AreaChart::new(points)
                                                    .id("dns-latency-area")
                                                    .x(|pt| pt.label.clone())
                                                    .y(|pt| pt.ms as f64)
                                                    .stroke(stroke_col)
                                                    .fill(linear_gradient(
                                                        180.0,
                                                        linear_color_stop(
                                                            stroke_col.opacity(fill_top),
                                                            0.0,
                                                        ),
                                                        linear_color_stop(
                                                            stroke_col.opacity(0.01),
                                                            1.0,
                                                        ),
                                                    ))
                                                    .natural()
                                                    .name("解析耗时")
                                                    .y_domain(
                                                        0.0,
                                                        (report.max_ms as f64 * 1.12).max(100.0),
                                                    )
                                                    .reference_line(median_ms as f64)
                                                    .y_axis(true)
                                                    .y_tick_count(3)
                                                    .y_tick_format(|v| {
                                                        format!("{:.0}ms", v.max(0.0))
                                                    })
                                                    .x_tick_count(6)
                                                    .grid(true)
                                                    .tooltip_title(|pt| {
                                                        SharedString::from(format!(
                                                            "第 {} 次 DNS 解析",
                                                            pt.index
                                                        ))
                                                    })
                                                    .tooltip_value(|pt, _, _| {
                                                        SharedString::from(format!("{} ms", pt.ms))
                                                    })
                                                    .appear_key(self.telemetry_seq),
                                            ),
                                    ),
                            ))
                        })
                    })
                    // Error Banners
                    .when(!d.result.is_empty(), |el| {
                        el.child(animated_panel(
                            "dns-result-panel",
                            h_flex()
                                .w_full()
                                .flex_shrink_0()
                                .px_4()
                                .py_1p5()
                                .bg(p.danger.opacity(0.10))
                                .border_b_1()
                                .border_color(p.danger.opacity(0.24))
                                .items_center()
                                .gap_2()
                                .child(
                                    Icon::new(IconName::CircleAlert)
                                        .size(px(12.5))
                                        .text_color(p.danger),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.danger)
                                        .child(d.result.clone()),
                                ),
                        ))
                    })
                    .when_some(d.data.as_ref().err(), |el, e| {
                        el.child(
                            div()
                                .w_full()
                                .flex_shrink_0()
                                .px_4()
                                .py_2()
                                .bg(p.danger.opacity(0.10))
                                .border_b_1()
                                .border_color(p.danger.opacity(0.25))
                                .text_xs()
                                .text_color(p.danger)
                                .child(e.clone()),
                        )
                    })
                    // 3. Clean Tree Controls Bar (+ On-Demand Batch Edit Bar ONLY when rows are checked)
                    .when(!d.remote && active_hosts.is_some(), |el| {
                        el.child(
                            v_flex()
                                .w_full()
                                .flex_shrink_0()
                                .px_4()
                                .py_2()
                                .gap_2()
                                .bg(p.canvas)
                                .border_b_1()
                                .border_color(p.border)
                                // On-demand Batch Edit Bar (appears ONLY when 1+ rows are checked)
                                .when(n > 0, |el| {
                                    el.child(animated_panel(
                                        "dns-batch-edit-bar",
                                        h_flex()
                                            .w_full()
                                            .gap_2()
                                            .items_center()
                                            .children([false, true].map(|fixed| {
                                                pill_btn(
                                                    format!("kind-{fixed}"),
                                                    if fixed {
                                                        "固定 IP".into()
                                                    } else {
                                                        "指定 DNS".into()
                                                    },
                                                    fixed == d.fixed,
                                                )
                                                .on_click(cx.listener(move |app, _, _, cx| {
                                                    app.dns.fixed = fixed;
                                                    cx.notify()
                                                }))
                                            }))
                                            .child(
                                                h_flex()
                                                    .flex_1()
                                                    .h(px(30.))
                                                    .items_center()
                                                    .px_2p5()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(p.border_strong)
                                                    .bg(p.surface)
                                                    .child(
                                                        div().flex_1().child(
                                                            Input::new(&d.address)
                                                                .appearance(false),
                                                        ),
                                                    ),
                                            )
                                            .child(
                                                h_flex()
                                                    .id("host-batch-apply")
                                                    .test_support()
                                                    .h(px(30.))
                                                    .px_3()
                                                    .rounded_lg()
                                                    .bg(p.primary_bg())
                                                    .text_color(p.accent_fg)
                                                    .items_center()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(p.primary_bg_hover()))
                                                    .on_click(cx.listener(|app, _, _, cx| {
                                                        let v = app
                                                            .dns
                                                            .address
                                                            .read(cx)
                                                            .value()
                                                            .trim()
                                                            .to_owned();
                                                        let t = if app.dns.fixed {
                                                            v
                                                        } else {
                                                            format!("server:{v}")
                                                        };
                                                        app.host_stage_edit(
                                                            Edit::Set(String::new(), t),
                                                            cx,
                                                        );
                                                    }))
                                                    .child(format!("批量更新 ({n})")),
                                            ),
                                    ))
                                })
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_1p5()
                                                .child(
                                                    pill_btn(
                                                        "select-all".into(),
                                                        if n > 0 && n == ids.len() {
                                                            "取消全选".into()
                                                        } else {
                                                            "全选当前".into()
                                                        },
                                                        false,
                                                    )
                                                    .on_click(cx.listener(move |app, _, _, cx| {
                                                        if app.dns.selected.len() == ids.len()
                                                            && !ids.is_empty()
                                                        {
                                                            app.dns.selected.clear();
                                                        } else {
                                                            app.dns.selected = ids.clone();
                                                        }
                                                        app.dns.confirm = false;
                                                        cx.notify();
                                                    })),
                                                )
                                                .when(n > 0, |el| {
                                                    el.child(
                                                        pill_btn(
                                                            "host-on".into(),
                                                            "启用".into(),
                                                            false,
                                                        )
                                                        .on_click(cx.listener(|app, _, _, cx| {
                                                            app.host_stage_edit(
                                                                Edit::Enable(true),
                                                                cx,
                                                            )
                                                        })),
                                                    )
                                                    .child(
                                                        pill_btn(
                                                            "host-off".into(),
                                                            "暂停".into(),
                                                            false,
                                                        )
                                                        .on_click(cx.listener(|app, _, _, cx| {
                                                            app.host_stage_edit(
                                                                Edit::Enable(false),
                                                                cx,
                                                            )
                                                        })),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("host-rm")
                                                            .px_2p5()
                                                            .py_1()
                                                            .rounded_lg()
                                                            .border_1()
                                                            .border_color(if d.confirm {
                                                                p.danger
                                                            } else {
                                                                p.danger.opacity(0.32)
                                                            })
                                                            .bg(if d.confirm {
                                                                p.danger
                                                            } else {
                                                                p.danger.opacity(0.08)
                                                            })
                                                            .text_xs()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(if d.confirm {
                                                                p.accent_fg
                                                            } else {
                                                                p.danger
                                                            })
                                                            .cursor_pointer()
                                                            .on_click(cx.listener(
                                                                |app, _, _, cx| {
                                                                    if app.dns.confirm {
                                                                        app.host_stage_edit(
                                                                            Edit::Remove,
                                                                            cx,
                                                                        )
                                                                    } else {
                                                                        app.dns.confirm = true;
                                                                        cx.notify();
                                                                    }
                                                                },
                                                            ))
                                                            .child(if d.confirm {
                                                                format!("确认删除 ({n})")
                                                            } else {
                                                                format!("删除 ({n})")
                                                            }),
                                                    )
                                                })
                                                .when(n == 0, |el| {
                                                    el.child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(p.fg_muted)
                                                            .child("点击行实时诊断 DNS · 点「编辑」修改规则 · 勾选可批量改"),
                                                    )
                                                }),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_1p5()
                                                .flex_shrink_0()
                                                .when(d.group_mode && !all_group_keys.is_empty(), |el| {
                                                    let keys = all_keys_for_toggle.clone();
                                                    el.child(
                                                        div()
                                                            .id("dns-expand-all")
                                                            .test_support()
                                                            .px_2()
                                                            .py(px(3.))
                                                            .rounded_md()
                                                            .border_1()
                                                            .border_color(p.border)
                                                            .bg(p.surface)
                                                            .text_size(px(11.))
                                                            .text_color(p.fg_secondary)
                                                            .cursor_pointer()
                                                            .hover(move |s| {
                                                                s.bg(p.surface_hover)
                                                                    .text_color(p.fg)
                                                            })
                                                            .on_click(cx.listener(
                                                                move |app, _, _, cx| {
                                                                    if all_expanded {
                                                                        app.dns
                                                                            .expanded_groups
                                                                            .clear();
                                                                        app.dns
                                                                            .fully_expanded_groups
                                                                            .clear();
                                                                    } else {
                                                                        for k in &keys {
                                                                            app.dns
                                                                                .expanded_groups
                                                                                .insert(k.clone());
                                                                        }
                                                                    }
                                                                    app.dns.group_anim_seq = app
                                                                        .dns
                                                                        .group_anim_seq
                                                                        .wrapping_add(1);
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .child(if all_expanded {
                                                                "全部折叠"
                                                            } else {
                                                                "全部展开"
                                                            }),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .id("dns-toggle-group-mode")
                                                        .test_support()
                                                        .px_2()
                                                        .py(px(3.))
                                                        .rounded_md()
                                                        .border_1()
                                                        .border_color(if d.group_mode {
                                                            p.accent.opacity(0.45)
                                                        } else {
                                                            p.border
                                                        })
                                                        .bg(if d.group_mode {
                                                            p.accent_soft
                                                        } else {
                                                            p.surface
                                                        })
                                                        .text_size(px(11.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(if d.group_mode {
                                                            p.accent
                                                        } else {
                                                            p.fg_muted
                                                        })
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(|app, _, _, cx| {
                                                            app.dns.group_mode =
                                                                !app.dns.group_mode;
                                                            cx.notify();
                                                        }))
                                                        .child(if d.group_mode {
                                                            "按组折叠"
                                                        } else {
                                                            "平铺列表"
                                                        }),
                                                ),
                                        ),
                                ),
                        )
                    })
                    // 4. Structured Column Header
                    .child(
                        h_flex()
                            .w_full()
                            .h(px(30.))
                            .flex_shrink_0()
                            .px_4()
                            .gap_3()
                            .items_center()
                            .bg(p.surface_subtle)
                            .border_b_1()
                            .border_color(p.border)
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg_muted)
                            .child(div().flex_1().min_w_0().child("主机名 / 模式"))
                            .child(div().w(px(86.)).flex_shrink_0().child("类型"))
                            .child(div().w(px(136.)).flex_shrink_0().child("目标地址 / DNS"))
                            .child(div().w(px(86.)).flex_shrink_0().text_right().child("操作")),
                    )
                    // 5. Scrollable Collapsible Tree Table
                    .child(
                        div()
                            .id("dns-host-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(
                                v_flex()
                                    .w_full()
                                    .flex_shrink_0()
                                    .pb(px(88.))
                                    .children(rows),
                            ),
                    ),
            )
            // Right Embedded Collapsible Real-Time DNS Diagnosis Drawer (Zero-Reflow Spring Slide)
            .children(diag_drawer)
    }
}
