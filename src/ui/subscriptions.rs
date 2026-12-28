use super::style::{Palette, animated_panel, card, color_dot, spinning_icon};
use super::*;
use crate::surge::{
    DeferredSubscription, ExternalResource, ResourceContentPreview, ResourceSourceKind,
    ResourceSyncState, apply_deferred_subscription_change, format_bytes, format_compact_count,
    format_masked_source_url, list_deferred_subscriptions, load_resource_preview, now_unix_secs,
    open_in_editor, reveal_in_finder,
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ResourceTab {
    All,
    ProxySources,
    RuleSets,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ResourceSort {
    Default,
    HitsDesc,
    SizeDesc,
    UpdatedDesc,
}

impl ResourceSort {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Default => Self::HitsDesc,
            Self::HitsDesc => Self::SizeDesc,
            Self::SizeDesc => Self::UpdatedDesc,
            Self::UpdatedDesc => Self::Default,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Default => "默认顺序",
            Self::HitsDesc => "按命中热度",
            Self::SizeDesc => "按规则/节点数",
            Self::UpdatedDesc => "按最近更新",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InspectorPreviewTab {
    Structured,
    RawFile,
}

pub(super) struct Panel {
    pub tab: ResourceTab,
    pub sort: ResourceSort,
    pub query: Entity<InputState>,
    pub replacement: Option<(String, Entity<InputState>)>,
    pub deferred_replacement: Option<(usize, String, Entity<InputState>)>,
    pub deferred_busy: bool,
    replacing: bool,
    pub selected_id: Option<String>,
    pub select_seq: u64,
    pub inspector_open: bool,
    pub topology_expanded: bool,
    pub privacy_mode: bool,
    pub revealed_ids: HashSet<String>,
    pub updating_ids: HashSet<String>,
    pub item_errors: HashMap<String, String>,
    pub preview_tab: InspectorPreviewTab,
    pub preview_expanded: bool,
    pub show_all_nodes: bool,
    pub cached_preview_id: Option<String>,
    pub cached_preview_masked: bool,
    pub cached_preview_limit: usize,
    pub cached_preview: Option<Result<ResourceContentPreview, String>>,
}

impl Panel {
    pub fn new(
        initial_resources: &[ExternalResource],
        window: &mut Window,
        cx: &mut Context<SurgePilotApp>,
    ) -> (Self, Subscription) {
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选订阅、规则集或策略组…"));
        let sub = cx.subscribe_in(&query, window, |_app, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        });
        let selected_id = initial_resources.first().map(|r| r.id.clone());
        let mut panel = Self {
            tab: ResourceTab::All,
            sort: ResourceSort::Default,
            query,
            replacement: None,
            deferred_replacement: None,
            deferred_busy: false,
            replacing: false,
            selected_id,
            select_seq: 1,
            inspector_open: true,
            topology_expanded: true,
            privacy_mode: true,
            revealed_ids: HashSet::new(),
            updating_ids: HashSet::new(),
            item_errors: HashMap::new(),
            preview_tab: InspectorPreviewTab::Structured,
            preview_expanded: false,
            show_all_nodes: false,
            cached_preview_id: None,
            cached_preview_masked: true,
            cached_preview_limit: 40,
            cached_preview: None,
        };
        if let Some(first) = initial_resources.first() {
            panel.ensure_preview_loaded(first);
        }
        (panel, sub)
    }

    pub(super) fn is_masked_for(&self, id: &str) -> bool {
        self.privacy_mode && !self.revealed_ids.contains(id)
    }

    pub(super) fn effective_state(
        &self,
        r: &ExternalResource,
        global_loading: bool,
    ) -> ResourceSyncState {
        if self.updating_ids.contains(&r.id) || (global_loading && !r.is_local) {
            return ResourceSyncState::Updating;
        }
        if let Some(err) = self.item_errors.get(&r.id) {
            return ResourceSyncState::Failed {
                message: err.clone(),
            };
        }
        r.sync_state.clone()
    }

    pub(super) fn ensure_preview_loaded(&mut self, resource: &ExternalResource) {
        let masked = self.is_masked_for(&resource.id);
        let limit = if self.preview_expanded { 200 } else { 40 };
        if self.cached_preview_id.as_deref() == Some(resource.id.as_str())
            && self.cached_preview_masked == masked
            && self.cached_preview_limit == limit
        {
            return;
        }
        self.cached_preview_id = Some(resource.id.clone());
        self.cached_preview_masked = masked;
        self.cached_preview_limit = limit;
        self.cached_preview = Some(load_resource_preview(resource, masked, limit));
    }

    pub(super) fn invalidate_preview(&mut self) {
        self.cached_preview_id = None;
        self.cached_preview = None;
    }
}

impl SurgePilotApp {
    pub(super) fn select_subscription_resource(&mut self, id: String, cx: &mut Context<Self>) {
        if self.subs.selected_id.as_deref() != Some(id.as_str()) {
            self.subs.replacement = None;
            self.subs.selected_id = Some(id.clone());
            self.subs.select_seq = self.subs.select_seq.wrapping_add(1);
            self.subs.preview_tab = InspectorPreviewTab::Structured;
            self.subs.preview_expanded = false;
            self.subs.show_all_nodes = false;
        }
        self.subs.inspector_open = true;
        if let Some(res) = self.external_resources.iter().find(|r| r.id == id).cloned() {
            self.subs.ensure_preview_loaded(&res);
        }
        cx.notify();
    }

    pub(super) fn toggle_subscriptions_privacy(&mut self, cx: &mut Context<Self>) {
        self.subs.privacy_mode = !self.subs.privacy_mode;
        self.subs.revealed_ids.clear();
        self.subs.invalidate_preview();
        if let Some(sel) = self.current_selected_resource().cloned() {
            self.subs.ensure_preview_loaded(&sel);
        }
        cx.notify();
    }

    fn toggle_single_link_visibility(&mut self, id: String, cx: &mut Context<Self>) {
        if self.subs.privacy_mode {
            if !self.subs.revealed_ids.insert(id.clone()) {
                self.subs.revealed_ids.remove(&id);
            }
        } else {
            self.subs.privacy_mode = true;
            self.subs.revealed_ids.clear();
        }
        self.subs.invalidate_preview();
        if let Some(res) = self.external_resources.iter().find(|r| r.id == id).cloned() {
            self.subs.ensure_preview_loaded(&res);
        }
        cx.notify();
    }

    pub(super) fn current_selected_resource(&self) -> Option<&ExternalResource> {
        if let Some(id) = self.subs.selected_id.as_deref() {
            if let Some(found) = self.external_resources.iter().find(|r| r.id == id) {
                return Some(found);
            }
        }
        self.external_resources.first()
    }

    pub(super) fn refresh_single_resource(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(resource) = self.external_resources.iter().find(|r| r.id == id).cloned() {
            self.start_resource_update(Some(resource), cx);
        }
    }

    pub(super) fn start_resource_update(
        &mut self,
        resource: Option<ExternalResource>,
        cx: &mut Context<Self>,
    ) {
        if self.subs.replacing {
            return;
        }
        if self.ext_loading || (resource.is_none() && !self.subs.updating_ids.is_empty()) {
            self.set_status("正在更新资源，请稍后再试", true, cx);
            return;
        }
        if let Some(r) = &resource {
            if !self.subs.updating_ids.insert(r.id.clone()) {
                return;
            }
        } else {
            self.ext_loading = true;
        }
        cx.notify();
        let profile = self.workspace.active_profile_name.clone();
        let groups = self.workspace.groups.clone();
        let task = cx.background_executor().spawn(async move {
            let result = update_external_resources(resource.as_ref(), &profile, &groups);
            (resource, result)
        });
        cx.spawn(async move |this, cx| {
            let (resource, result) = task.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(r) = &resource {
                    app.subs.updating_ids.remove(&r.id);
                } else {
                    app.ext_loading = false;
                }
                match result {
                    Ok(update) => {
                        if let Some(r) = resource {
                            app.subs.item_errors.remove(&r.id);
                            // Concurrent single updates must not overwrite each other's rows.
                            if let Some(row) = app
                                .external_resources
                                .iter_mut()
                                .find(|item| item.id == r.id)
                                && let Some(new) =
                                    update.list.into_iter().find(|item| item.id == r.id)
                            {
                                *row = new;
                            }
                        } else {
                            app.subs.item_errors.retain(|id, _| {
                                !update
                                    .list
                                    .iter()
                                    .any(|r| &r.id == id && !r.is_local && r.cli_key.is_some())
                            });
                            app.external_resources = update.list;
                        }
                        let has_issues = !update.issues.is_empty();
                        app.subs.item_errors.extend(update.issues);
                        app.subs.invalidate_preview();
                        if let Some(sel) = app.current_selected_resource().cloned() {
                            app.subs.ensure_preview_loaded(&sel);
                        }
                        app.set_status(update.message, has_issues, cx);
                    }
                    Err(err) => {
                        let message = if let Some(r) = resource {
                            app.subs.item_errors.insert(r.id, err.clone());
                            format!("更新异常 · {}：{err}", r.title)
                        } else {
                            format!("更新订阅/规则集失败：{err}")
                        };
                        app.set_status(message, true, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn confirm_subscription_replacement(&mut self, cx: &mut Context<Self>) {
        let Some((id, input)) = &self.subs.replacement else {
            return;
        };
        let Some(r) = self.current_selected_resource().filter(|r| &r.id == id) else {
            return;
        };
        if self.busy || self.ext_loading || !self.subs.updating_ids.is_empty() {
            self.set_status("请等待当前操作完成", true, cx);
            return;
        }
        if self.dns.has_draft() {
            self.set_status("请先保存或放弃 Host 草稿", true, cx);
            return;
        }
        let old = r.raw_source.clone();
        let id = id.clone();
        let new = input.read(cx).value().trim().to_owned();
        let mut candidate = self.workspace.clone();
        self.busy = true;
        self.subs.replacing = true;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let result = candidate.replace_subscription(&old, &new).map(|_| {
                candidate.groups = crate::surge::get_live_policy_groups();
                let list = fetch_external_resources_with_groups(
                    &candidate.active_profile_name,
                    &candidate.groups,
                );
                let selected = list
                    .iter()
                    .find(|r| r.source_kind == ResourceSourceKind::Include && r.raw_source == new)
                    .map(|r| r.id.clone());
                (list, selected)
            });
            (candidate, result, list_backups())
        });
        cx.spawn(async move |this, cx| {
            let (candidate, result, backups) = task.await;
            let _ = this.update(cx, |app, cx| {
                app.busy = false;
                app.subs.replacing = false;
                app.backups = backups;
                app.backups_panel.invalidate_caches();
                match result {
                    Err(reason) => {
                        if candidate.error.is_some() {
                            app.saved.error = candidate.error.clone();
                            app.workspace.error = candidate.error;
                        }
                        app.set_status(reason, true, cx);
                    }
                    Ok((list, selected)) => {
                        app.workspace.sync_subscription_baseline(&candidate);
                        app.saved.sync_subscription_baseline(&candidate);
                        if !app.dns.has_draft() {
                            app.dns.reload_from_disk();
                        }
                        app.subs.replacement = None;
                        app.subs.item_errors.remove(&id);
                        app.subs.revealed_ids.clear();
                        app.subs.privacy_mode = true;
                        app.subs.invalidate_preview();
                        app.external_resources = list;
                        if app.subs.selected_id.as_ref() == Some(&id) {
                            app.subs.selected_id = selected;
                        }
                        if let Some(r) = app.current_selected_resource().cloned() {
                            app.subs.ensure_preview_loaded(&r);
                        }
                        app.set_status("已替换订阅链接并重载配置", false, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn replacement_control(
        &self,
        r: &ExternalResource,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.subs.replacing {
            return div()
                .text_xs()
                .text_color(p.accent)
                .child("正在备份、校验并重载配置…")
                .into_any_element();
        }
        let id = r.id.clone();
        let Some((_, input)) = self
            .subs
            .replacement
            .as_ref()
            .filter(|(target, _)| target == &id)
        else {
            return div()
                .id("insp-replace-link")
                .test_support()
                .text_xs()
                .text_color(p.accent)
                .cursor_pointer()
                .hover(|s| s.underline())
                .child("替换链接")
                .on_click(cx.listener(move |app, _, window, cx| {
                    if app.workspace.is_draft_mode || app.workspace.error.is_some() {
                        app.set_status("草稿或只读模式下不能替换订阅", true, cx);
                        return;
                    }
                    let input =
                        cx.new(|cx| InputState::new(window, cx).placeholder("粘贴新的订阅链接"));
                    input.update(cx, |state, cx| state.set_masked(true, window, cx));
                    window.focus(&input.read(cx).focus_handle(cx), cx);
                    app.subs.replacement = Some((id.clone(), input));
                    cx.notify();
                }))
                .into_any_element();
        };
        v_flex()
            .w_full()
            .gap_2()
            .p_2p5()
            .rounded_lg()
            .border_1()
            .border_color(p.border)
            .child(Input::new(input).mask_toggle())
            .child(
                div()
                    .text_xs()
                    .text_color(p.fg_secondary)
                    .whitespace_normal()
                    .child("确认后将备份主配置，替换此链接并重载 Surge。"),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_3()
                    .text_xs()
                    .child(
                        div()
                            .id("insp-cancel-replace")
                            .test_support()
                            .cursor_pointer()
                            .text_color(p.fg_secondary)
                            .child("取消")
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.subs.replacement = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("insp-confirm-replace")
                            .test_support()
                            .cursor_pointer()
                            .bg(p.accent)
                            .text_color(p.accent_fg)
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .child("确认替换")
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.confirm_subscription_replacement(cx)
                            })),
                    ),
            )
            .into_any_element()
    }

    fn copy_resource_source(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(res) = self.external_resources.iter().find(|r| r.id == id).cloned() else {
            return;
        };
        let to_copy = if res.is_local {
            res.local_file_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| res.raw_source.clone())
        } else {
            res.raw_source.clone()
        };
        cx.write_to_clipboard(ClipboardItem::new_string(to_copy));
        let msg = if res.is_local {
            format!("已复制本地文件路径（{}）", res.title)
        } else if res.is_proxy_source() {
            format!("已复制 {} 完整订阅链接（含私有凭据，请勿分享）", res.title)
        } else {
            format!("已复制 {} 完整规则集 URL", res.title)
        };
        self.set_status(msg, false, cx);
    }

    fn reveal_resource_file(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(res) = self.external_resources.iter().find(|r| r.id == id).cloned() else {
            return;
        };
        let Some(path) = res.local_file_path.as_deref() else {
            self.set_status("暂无本地文件或缓存可定位，请先刷新该资源", true, cx);
            return;
        };
        match reveal_in_finder(path) {
            Ok(()) => self.set_status(
                format!(
                    "已在 {} 中显示 {}",
                    crate::platform::file_manager_name(),
                    res.title
                ),
                false,
                cx,
            ),
            Err(e) => self.set_status(e, true, cx),
        }
    }

    fn open_resource_file(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(res) = self.external_resources.iter().find(|r| r.id == id).cloned() else {
            return;
        };
        let Some(path) = res.local_file_path.as_deref() else {
            self.set_status("暂无本地文件或缓存可打开，请先刷新该资源", true, cx);
            return;
        };
        match open_in_editor(path) {
            Ok(()) => self.set_status(format!("已用默认编辑器打开 {}", res.title), false, cx),
            Err(e) => self.set_status(e, true, cx),
        }
    }

    fn jump_to_routes_for_policy(
        &mut self,
        policy: String,
        source_title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.filter_group_id = Some(policy.clone());
        self.kind_filter = RuleKindFilter::All;
        self.search_input
            .update(cx, |inp, cx| inp.set_value("", window, cx));
        self.switch_view(ActiveView::Routes, cx);
        self.set_status(
            format!("已切换至路由规则并筛选策略「{policy}」（关联自 {source_title}）"),
            false,
            cx,
        );
    }

    fn jump_to_policy_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        self.expanded_group_nodes = Some(group_id.clone());
        self.group_expand_seq = self.group_expand_seq.wrapping_add(1);
        self.switch_view(ActiveView::Groups, cx);
        self.set_status(format!("已定位并展开策略组「{group_id}」"), false, cx);
    }

    fn jump_diagnose_sample(
        &mut self,
        domain: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.diag_input
            .update(cx, |inp, cx| inp.set_value(domain.clone(), window, cx));
        self.switch_view(ActiveView::Diagnostics, cx);
        self.run_diagnostics_for(&domain, cx);
        self.set_status(
            format!("正在用示例域名 {domain} 验证 {title} 命中路径…"),
            false,
            cx,
        );
    }

    pub(super) fn render_subscriptions_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let now_ts = now_unix_secs();

        let query_raw = self.subs.query.read(cx).value().trim().to_string();
        let query_lower = query_raw.to_lowercase();

        let proxy_total = self
            .external_resources
            .iter()
            .filter(|r| r.is_proxy_source())
            .count();
        let ruleset_total = self
            .external_resources
            .iter()
            .filter(|r| !r.is_proxy_source())
            .count();

        let mut filtered: Vec<&ExternalResource> = self
            .external_resources
            .iter()
            .filter(|r| match self.subs.tab {
                ResourceTab::All => true,
                ResourceTab::ProxySources => r.is_proxy_source(),
                ResourceTab::RuleSets => !r.is_proxy_source(),
            })
            .filter(|r| {
                if query_lower.is_empty() {
                    return true;
                }
                let policies = r.bound_policies.join(" ").to_lowercase();
                r.title.to_lowercase().contains(&query_lower)
                    || r.type_badge.to_lowercase().contains(&query_lower)
                    || r.source_host_tag().to_lowercase().contains(&query_lower)
                    || policies.contains(&query_lower)
                    || (!self.subs.is_masked_for(&r.id)
                        && r.raw_source.to_lowercase().contains(&query_lower))
            })
            .collect();

        match self.subs.sort {
            ResourceSort::Default => {}
            ResourceSort::HitsDesc => {
                filtered.sort_by(|a, b| {
                    b.hit_count
                        .cmp(&a.hit_count)
                        .then_with(|| b.item_count.unwrap_or(0).cmp(&a.item_count.unwrap_or(0)))
                        .then_with(|| a.title.cmp(&b.title))
                });
            }
            ResourceSort::SizeDesc => {
                filtered.sort_by(|a, b| {
                    b.item_count
                        .unwrap_or(0)
                        .cmp(&a.item_count.unwrap_or(0))
                        .then_with(|| a.title.cmp(&b.title))
                });
            }
            ResourceSort::UpdatedDesc => {
                filtered.sort_by(|a, b| {
                    b.updated_at_ts
                        .unwrap_or(0)
                        .cmp(&a.updated_at_ts.unwrap_or(0))
                        .then_with(|| a.title.cmp(&b.title))
                });
            }
        }

        let selected = self
            .subs
            .selected_id
            .as_deref()
            .and_then(|id| self.external_resources.iter().find(|r| r.id == id))
            .or_else(|| filtered.first().copied())
            .or_else(|| self.external_resources.first());

        let topology = self.render_topology_overview(p, now_ts, cx);
        let master = self.render_resource_table(
            p,
            now_ts,
            &filtered,
            proxy_total,
            ruleset_total,
            &query_raw,
            selected.map(|r| r.id.as_str()),
            cx,
        );
        let inspector = if self.subs.inspector_open {
            selected.map(|res| {
                self.render_resource_inspector(p, now_ts, res, cx)
                    .into_any_element()
            })
        } else {
            None
        };

        let deferred_subs = list_deferred_subscriptions(&self.workspace.active_profile_name);
        let deferred_card = self.render_deferred_subscriptions_card(p, &deferred_subs, cx);

        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .p_4()
            .gap_3()
            .overflow_hidden()
            .child(topology)
            .children(deferred_card)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap_3()
                    .items_stretch()
                    .child(master)
                    .children(inspector),
            )
    }

    fn apply_deferred_change(
        &mut self,
        item: DeferredSubscription,
        new_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.subs.deferred_busy {
            self.set_status("请等待当前操作完成", true, cx);
            return;
        }
        if self.dns.has_draft() {
            self.set_status("请先保存或放弃 Host 草稿", true, cx);
            return;
        }
        let profile = self.workspace.active_profile_name.clone();
        let profile_for_task = profile.clone();
        self.busy = true;
        self.subs.deferred_busy = true;
        cx.notify();

        let task = cx.background_executor().spawn(async move {
            apply_deferred_subscription_change(
                &profile_for_task,
                item.line_index,
                &item.original_url,
                new_url,
            )
        });

        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                app.busy = false;
                app.subs.deferred_busy = false;
                app.backups = list_backups();
                app.backups_panel.invalidate_caches();
                match result {
                    Ok(_) => {
                        let ws = SurgeWorkspace::load();
                        app.saved = ws.clone();
                        app.workspace = ws;
                        if !app.dns.has_draft() {
                            app.dns.reload_from_disk();
                        }
                        app.subs.deferred_replacement = None;
                        app.subs.invalidate_preview();
                        app.external_resources = fetch_external_resources_with_groups(
                            &app.workspace.active_profile_name,
                            &app.workspace.groups,
                        );
                        app.set_status("已启用该订阅链接并刷新配置", false, cx);
                    }
                    Err(e) => {
                        app.set_status(e, true, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn render_deferred_subscriptions_card(
        &self,
        p: Palette,
        deferred: &[DeferredSubscription],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if deferred.is_empty() {
            return None;
        }

        let rows: Vec<AnyElement> = deferred
            .iter()
            .map(|item| {
                let url_label = if self.subs.privacy_mode {
                    format_masked_source_url(&item.original_url, true)
                } else {
                    item.original_url.clone()
                };
                let key = format!("{}-{}", item.line_index, item.original_url);
                let is_editing = self
                    .subs
                    .deferred_replacement
                    .as_ref()
                    .is_some_and(|(idx, url, _)| *idx == item.line_index && url == &item.original_url);
                let busy = self.subs.deferred_busy || self.busy;

                let buttons: AnyElement = if busy {
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .child(spinning_icon(
                            format!("deferred-spin-{key}"),
                            px(12.),
                            p.accent,
                        ))
                        .child("处理中…")
                        .into_any_element()
                } else {
                    h_flex()
                        .items_center()
                        .gap_2p5()
                        .flex_shrink_0()
                        .text_xs()
                        .child(
                            div()
                                .id(SharedString::from(format!("deferred-restore-{key}")))
                                .test_support()
                                .cursor_pointer()
                                .text_color(p.accent)
                                .hover(|s| s.underline())
                                .child("恢复原链接")
                                .on_click(cx.listener({
                                    let item = item.clone();
                                    move |app, _, _, cx| app.apply_deferred_change(item.clone(), None, cx)
                                })),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("deferred-replace-{key}")))
                                .test_support()
                                .cursor_pointer()
                                .text_color(p.accent)
                                .hover(|s| s.underline())
                                .child("替换链接")
                                .on_click(cx.listener({
                                    let item = item.clone();
                                    move |app, _, window, cx| {
                                        let input = cx.new(|cx| {
                                            InputState::new(window, cx)
                                                .placeholder("粘贴新的订阅链接")
                                        });
                                        input.update(cx, |state, cx| {
                                            state.set_masked(true, window, cx)
                                        });
                                        window.focus(&input.read(cx).focus_handle(cx), cx);
                                        app.subs.deferred_replacement = Some((
                                            item.line_index,
                                            item.original_url.clone(),
                                            input,
                                        ));
                                        cx.notify();
                                    }
                                })),
                        )
                        .into_any_element()
                };

                let mut row = v_flex()
                    .w_full()
                    .py_1p5()
                    .gap_2()
                    .border_t_1()
                    .border_color(p.border.opacity(0.6))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(p.fg_secondary)
                                    .truncate()
                                    .child(url_label),
                            )
                            .child(buttons),
                    );

                if is_editing {
                    if let Some((_, _, input)) = &self.subs.deferred_replacement {
                        row = row.child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .child(Input::new(input).mask_toggle())
                                .child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .text_xs()
                                        .child(
                                            div()
                                                .text_color(p.fg_muted)
                                                .child("确认后备份主配置并重启引擎下载；若仍失败会自动回滚。"),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_3()
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "deferred-cancel-{key}"
                                                        )))
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .text_color(p.fg_secondary)
                                                        .child("取消")
                                                        .on_click(cx.listener(|app, _, _, cx| {
                                                            app.subs.deferred_replacement = None;
                                                            cx.notify();
                                                        })),
                                                )
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "deferred-confirm-{key}"
                                                        )))
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .bg(p.accent)
                                                        .text_color(p.accent_fg)
                                                        .px_3()
                                                        .py_1p5()
                                                        .rounded_md()
                                                        .child("确认替换")
                                                        .on_click(cx.listener({
                                                            let item = item.clone();
                                                            let input = input.clone();
                                                            move |app, _, _, cx| {
                                                                let value = input
                                                                    .read(cx)
                                                                    .value()
                                                                    .trim()
                                                                    .to_string();
                                                                app.apply_deferred_change(
                                                                    item.clone(),
                                                                    Some(value),
                                                                    cx,
                                                                );
                                                            }
                                                        })),
                                                ),
                                        ),
                                ),
                        );
                    }
                }

                row.into_any_element()
            })
            .collect();

        Some(
            card(p)
                .p_3()
                .gap_2()
                .flex_shrink_0()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::CircleAlert)
                                .size(px(14.))
                                .text_color(p.warning),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.fg)
                                .child(format!("导入时暂缓的订阅（{} 个）", deferred.len())),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .child("原链接下载失败已暂时注释，主配置保持运行；可恢复或替换后自动下载启用。"),
                        ),
                )
                .child(
                    div()
                        .id("deferred-subs-scroll")
                        .w_full()
                        .max_h(px(180.))
                        .overflow_y_scrollbar()
                        .children(rows),
                )
                .into_any_element(),
        )
    }

    fn render_topology_overview(
        &self,
        p: Palette,
        _now_ts: u64,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let proxy_sources: Vec<&ExternalResource> = self
            .external_resources
            .iter()
            .filter(|r| r.is_proxy_source())
            .collect();
        let rulesets: Vec<&ExternalResource> = self
            .external_resources
            .iter()
            .filter(|r| !r.is_proxy_source())
            .collect();

        let total_nodes: usize = proxy_sources.iter().filter_map(|r| r.item_count).sum();
        let total_rules: usize = rulesets.iter().filter_map(|r| r.item_count).sum();
        let total_hits: usize = rulesets.iter().map(|r| r.hit_count).sum();

        let mut failed_count = 0usize;
        let mut stale_count = 0usize;
        for r in &self.external_resources {
            match self.subs.effective_state(r, self.ext_loading) {
                ResourceSyncState::Failed { .. } => failed_count += 1,
                ResourceSyncState::Stale { .. } => stale_count += 1,
                _ => {}
            }
        }

        // Collect unique consumer policy groups referenced across proxy sources and rulesets
        let mut linked_groups: Vec<String> = Vec::new();
        for r in &self.external_resources {
            for g in &r.bound_policies {
                if !linked_groups.contains(g) {
                    linked_groups.push(g.clone());
                }
            }
        }

        // Compute distribution bar across bound policies (by hit count if available, else by ruleset count)
        let mut policy_weights: Vec<(String, usize)> = Vec::new();
        let use_hits = total_hits > 0;
        let mut map: HashMap<String, usize> = HashMap::new();
        for r in &rulesets {
            let pol = r
                .bound_policies
                .first()
                .cloned()
                .unwrap_or_else(|| "其他".to_string());
            let w = if use_hits {
                r.hit_count
            } else {
                r.item_count.unwrap_or(1).max(1)
            };
            *map.entry(pol).or_insert(0) += w;
        }
        for (k, v) in map {
            if v > 0 {
                policy_weights.push((k, v));
            }
        }
        policy_weights.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let total_weight: usize = policy_weights.iter().map(|(_, v)| *v).sum::<usize>().max(1);

        let selected_id = self.subs.selected_id.as_deref();
        let source_chips: Vec<AnyElement> = proxy_sources
            .iter()
            .take(2)
            .enumerate()
            .map(|(idx, r)| {
                let is_sel = selected_id == Some(r.id.as_str());
                let rid = r.id.clone();
                let st = self.subs.effective_state(r, self.ext_loading);
                let dot_col = state_color(&st, p);
                h_flex()
                    .id(SharedString::from(format!("topo-src-{idx}")))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .items_center()
                    .gap_1p5()
                    .max_w(px(238.))
                    .cursor_pointer()
                    .when(is_sel, |el| {
                        el.bg(p.accent_soft)
                            .border_color(p.accent.opacity(0.6))
                            .text_color(p.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!is_sel, |el| {
                        el.bg(p.surface_subtle)
                            .border_color(p.border)
                            .text_color(p.fg)
                            .hover(move |s| {
                                s.bg(p.surface_hover).border_color(p.accent.opacity(0.5))
                            })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_subscription_resource(rid.clone(), cx);
                    }))
                    .child(color_dot(dot_col, px(6.)))
                    .child(div().text_xs().truncate().child(r.title.clone()))
                    .when_some(r.item_count, |el, n| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .flex_shrink_0()
                                .child(format!("{n}")),
                        )
                    })
                    .into_any_element()
            })
            .collect();

        let extra_sources = proxy_sources.len().saturating_sub(2);

        let group_chips: Vec<AnyElement> = linked_groups
            .iter()
            .take(4)
            .enumerate()
            .map(|(idx, g)| {
                let gcol = p.group_color(g);
                let gid = g.clone();
                let is_builtin = g == "DIRECT" || g == "REJECT";
                h_flex()
                    .id(SharedString::from(format!("topo-grp-{idx}")))
                    .test_support()
                    .px_2()
                    .py_0p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(gcol.opacity(0.28))
                    .bg(gcol.opacity(0.10))
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .hover(move |s| s.bg(gcol.opacity(0.18)).border_color(gcol))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if is_builtin {
                            this.jump_to_routes_for_policy(
                                gid.clone(),
                                "拓扑概览".to_string(),
                                window,
                                cx,
                            );
                        } else {
                            this.jump_to_policy_group(gid.clone(), cx);
                        }
                    }))
                    .child(color_dot(gcol, px(5.)))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(gcol)
                            .child(g.clone()),
                    )
                    .into_any_element()
            })
            .collect();

        let extra_groups = linked_groups.len().saturating_sub(4);

        let bar_segments: Vec<AnyElement> = policy_weights
            .iter()
            .map(|(pol, weight)| {
                let ratio = (*weight as f32 / total_weight as f32).max(0.06);
                div()
                    .h_full()
                    .flex_grow(ratio)
                    .bg(p.group_color(pol))
                    .into_any_element()
            })
            .collect();

        let legend_items: Vec<AnyElement> = policy_weights
            .iter()
            .take(3)
            .map(|(pol, weight)| {
                let pct = ((*weight as f64 / total_weight as f64) * 100.0).round() as usize;
                let gcol = p.group_color(pol);
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(color_dot(gcol, px(6.)))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_secondary)
                            .child(pol.clone()),
                    )
                    .child(div().text_xs().text_color(p.fg_muted).child(if use_hits {
                        format!("{weight} · {pct}%")
                    } else {
                        format!("{pct}%")
                    }))
                    .into_any_element()
            })
            .collect();

        card(p)
            .px_4()
            .py_2()
            .flex()
            .flex_col()
            .gap_1p5()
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
                                    .child("外部资源拓扑与负载"),
                            )
                            .child(div().text_xs().text_color(p.fg_muted).child(format!(
                                "共 {total_nodes} 个可用节点 · {} 条规则",
                                format_compact_count(total_rules)
                            )))
                            .when(failed_count > 0, |el| {
                                el.child(
                                    h_flex()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(p.danger.opacity(0.13))
                                        .items_center()
                                        .gap_1()
                                        .child(color_dot(p.danger, px(5.)))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.danger)
                                                .child(format!("{failed_count} 项更新异常")),
                                        ),
                                )
                            })
                            .when(stale_count > 0, |el| {
                                el.child(
                                    h_flex()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(p.warning.opacity(0.14))
                                        .items_center()
                                        .gap_1()
                                        .child(color_dot(p.warning, px(5.)))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.warning)
                                                .child(format!("{stale_count} 项待更新")),
                                        ),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .id("subs-toggle-topology")
                            .test_support()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).text_color(p.fg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.subs.topology_expanded = !this.subs.topology_expanded;
                                cx.notify();
                            }))
                            .child(if self.subs.topology_expanded {
                                "收起概览"
                            } else {
                                "展开概览"
                            })
                            .child(
                                Icon::new(if self.subs.topology_expanded {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .size(px(12.))
                                .text_color(p.fg_muted),
                            ),
                    ),
            )
            .when(self.subs.topology_expanded, |el| {
                el.child(
                    h_flex()
                        .w_full()
                        .pt_1()
                        .border_t_1()
                        .border_color(p.border)
                        .items_center()
                        .gap_3()
                        // Stage 1: Proxy sources
                        .child(
                            v_flex()
                                .w(px(252.))
                                .flex_shrink_0()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Icon::new(IconName::Globe)
                                                .size(px(12.))
                                                .text_color(p.accent),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg_secondary)
                                                .child(format!("{} 个节点源", proxy_sources.len())),
                                        ),
                                )
                                .child(h_flex().flex_wrap().gap_1().children(source_chips).when(
                                    extra_sources > 0,
                                    |e| {
                                        e.child(
                                            div()
                                                .px_1p5()
                                                .py_1()
                                                .rounded_md()
                                                .bg(p.surface_subtle)
                                                .border_1()
                                                .border_color(p.border)
                                                .text_xs()
                                                .text_color(p.fg_muted)
                                                .child(format!("+{extra_sources}")),
                                        )
                                    },
                                )),
                        )
                        .child(
                            Icon::new(IconName::ArrowRight)
                                .size(px(13.))
                                .text_color(p.fg_muted.opacity(0.6)),
                        )
                        // Stage 2: Linked policy groups
                        .child(
                            v_flex()
                                .w(px(206.))
                                .flex_shrink_0()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Icon::new(IconName::LayoutDashboard)
                                                .size(px(12.))
                                                .text_color(p.violet),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg_secondary)
                                                .child(format!(
                                                    "{} 个关联策略组",
                                                    linked_groups.len()
                                                )),
                                        ),
                                )
                                .child(h_flex().flex_wrap().gap_1().children(group_chips).when(
                                    extra_groups > 0,
                                    |e| {
                                        e.child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_md()
                                                .bg(p.surface_subtle)
                                                .text_xs()
                                                .text_color(p.fg_muted)
                                                .child(format!("+{extra_groups}")),
                                        )
                                    },
                                )),
                        )
                        .child(
                            Icon::new(IconName::ArrowRight)
                                .size(px(13.))
                                .text_color(p.fg_muted.opacity(0.6)),
                        )
                        // Stage 3: RuleSet load & policy distribution bar
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1p5()
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_1p5()
                                                .child(
                                                    Icon::new(IconName::FileText)
                                                        .size(px(12.))
                                                        .text_color(p.teal),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(p.fg_secondary)
                                                        .child(format!(
                                                            "{} 个规则集",
                                                            rulesets.len()
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if use_hits {
                                                    p.accent
                                                } else {
                                                    p.fg_muted
                                                })
                                                .child(if use_hits {
                                                    format!("{total_hits} 次命中")
                                                } else {
                                                    format!(
                                                        "{} 条规则",
                                                        format_compact_count(total_rules)
                                                    )
                                                }),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .h(px(7.))
                                        .rounded_full()
                                        .bg(p.surface_subtle)
                                        .overflow_hidden()
                                        .gap(px(1.5))
                                        .children(bar_segments),
                                )
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .gap_x_3()
                                        .gap_y_0p5()
                                        .children(legend_items),
                                ),
                        ),
                )
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn render_resource_table(
        &self,
        p: Palette,
        now_ts: u64,
        filtered: &[&ExternalResource],
        proxy_total: usize,
        ruleset_total: usize,
        query_raw: &str,
        selected_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let total_all = self.external_resources.len();
        let tab_items: [(ResourceTab, &str, usize, &str); 3] = [
            (ResourceTab::All, "全部", total_all, "subs-tab-all"),
            (
                ResourceTab::ProxySources,
                "机场与节点源",
                proxy_total,
                "subs-tab-proxy",
            ),
            (
                ResourceTab::RuleSets,
                "外部规则集",
                ruleset_total,
                "subs-tab-ruleset",
            ),
        ];

        let tabs: Vec<_> = tab_items
            .into_iter()
            .map(|(tab, label, count, id)| {
                let active = self.subs.tab == tab;
                h_flex()
                    .id(id)
                    .test_support()
                    .px_2p5()
                    .py_1()
                    .rounded_lg()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .cursor_pointer()
                    .when(active, |el| {
                        el.bg(p.surface)
                            .text_color(p.fg)
                            .font_weight(FontWeight::SEMIBOLD)
                            .shadow(p.card_shadows())
                    })
                    .when(!active, |el| {
                        el.text_color(p.fg_muted)
                            .hover(move |s| s.text_color(p.fg).bg(p.surface.opacity(0.6)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.subs.tab = tab;
                        cx.notify();
                    }))
                    .child(label)
                    .child(
                        div()
                            .px_1p5()
                            .rounded_full()
                            .bg(if active {
                                p.accent_soft
                            } else {
                                p.canvas.opacity(0.85)
                            })
                            .text_color(if active { p.accent } else { p.fg_muted })
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!("{count}")),
                    )
            })
            .collect();

        let rows: Vec<AnyElement> = if filtered.is_empty() {
            vec![
                v_flex()
                    .w_full()
                    .py_10()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(40.))
                            .h(px(40.))
                            .rounded_full()
                            .bg(p.surface_subtle)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::RefreshCw)
                                    .size(px(18.))
                                    .text_color(p.fg_muted),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg)
                            .child(if query_raw.is_empty() {
                                "当前分类下暂无外部资源"
                            } else {
                                "没有匹配的订阅或规则集"
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child("尝试切换分类标签或清空筛选关键词"),
                    )
                    .into_any_element(),
            ]
        } else {
            filtered
                .iter()
                .enumerate()
                .map(|(idx, r)| {
                    self.render_table_row(p, now_ts, idx, r, selected_id == Some(r.id.as_str()), cx)
                        .into_any_element()
                })
                .collect()
        };

        let failed_in_view = filtered
            .iter()
            .filter(|r| {
                matches!(
                    self.subs.effective_state(r, self.ext_loading),
                    ResourceSyncState::Failed { .. }
                )
            })
            .count();
        let stale_in_view = filtered
            .iter()
            .filter(|r| {
                matches!(
                    self.subs.effective_state(r, self.ext_loading),
                    ResourceSyncState::Stale { .. }
                )
            })
            .count();
        let footer_summary = if failed_in_view > 0 {
            format!(
                "共 {} 项 · {} 项更新异常（可点击重试）",
                filtered.len(),
                failed_in_view
            )
        } else if stale_in_view > 0 {
            format!(
                "共 {} 项 · {} 项超过 3 天未更新",
                filtered.len(),
                stale_in_view
            )
        } else {
            format!("共 {} 项 · 已全部同步", filtered.len())
        };

        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_2p5()
            // Controls row: Tabs + Search + Sort + Inspector toggle
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .p_0p5()
                            .rounded_xl()
                            .bg(p.surface_subtle)
                            .border_1()
                            .border_color(p.border)
                            .gap_0p5()
                            .children(tabs),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .id("subs-sort-btn")
                                    .test_support()
                                    .h(px(30.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(if self.subs.sort == ResourceSort::Default {
                                        p.border_strong
                                    } else {
                                        p.accent.opacity(0.5)
                                    })
                                    .bg(if self.subs.sort == ResourceSort::Default {
                                        p.surface
                                    } else {
                                        p.accent_soft
                                    })
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(if self.subs.sort == ResourceSort::Default {
                                        p.fg_secondary
                                    } else {
                                        p.accent
                                    })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.subs.sort = this.subs.sort.next();
                                        cx.notify();
                                    }))
                                    .child(
                                        Icon::new(IconName::SortDescending)
                                            .size(px(12.))
                                            .text_color(
                                                if self.subs.sort == ResourceSort::Default {
                                                    p.fg_muted
                                                } else {
                                                    p.accent
                                                },
                                            ),
                                    )
                                    .child(self.subs.sort.label()),
                            )
                            .when(!self.subs.inspector_open, |el| {
                                el.child(
                                    h_flex()
                                        .id("subs-open-inspector")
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
                                        .text_color(p.fg)
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(p.surface_hover).border_color(p.accent)
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.subs.inspector_open = true;
                                            if let Some(sel) =
                                                this.current_selected_resource().cloned()
                                            {
                                                this.subs.ensure_preview_loaded(&sel);
                                            }
                                            cx.notify();
                                        }))
                                        .child(
                                            Icon::new(IconName::PanelRightOpen)
                                                .size(px(13.))
                                                .text_color(p.accent),
                                        )
                                        .child("详情"),
                                )
                            }),
                    ),
            )
            // Table Card
            .child(
                card(p)
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    // Table Header
                    .child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_3p5()
                            .py_2()
                            .gap_2()
                            .bg(p.surface_subtle)
                            .border_b_1()
                            .border_color(p.border)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg_muted)
                            .child(div().flex_1().min_w_0().child("名称与来源"))
                            .child(div().w(px(72.)).flex_shrink_0().child("规模 / 命中"))
                            .child(div().w(px(82.)).flex_shrink_0().child("关联策略"))
                            .child(div().w(px(74.)).flex_shrink_0().child("状态"))
                            .child(div().w(px(44.)).flex_shrink_0().text_right().child("更新"))
                            .child(div().w(px(50.)).flex_shrink_0().text_right().child("操作")),
                    )
                    // Rows
                    .child(
                        div()
                            .id("subs-table-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(v_flex().w_full().flex_shrink_0().children(rows)),
                    )
                    // Table Footer
                    .child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_3p5()
                            .py_2()
                            .bg(p.surface_subtle)
                            .border_t_1()
                            .border_color(p.border)
                            .justify_between()
                            .items_center()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child(footer_summary)
                            .child("点击行查看节点、规则内容与文件操作"),
                    ),
            )
    }

    fn render_table_row(
        &self,
        p: Palette,
        now_ts: u64,
        idx: usize,
        r: &ExternalResource,
        is_selected: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let st = self.subs.effective_state(r, self.ext_loading);
        let is_updating = matches!(st, ResourceSyncState::Updating);
        let is_failed = matches!(st, ResourceSyncState::Failed { .. });

        let (icon_name, icon_col) = match r.source_kind {
            ResourceSourceKind::Include | ResourceSourceKind::PolicyPath => {
                (IconName::Globe, p.accent)
            }
            ResourceSourceKind::LocalList if r.is_proxy_source() => (IconName::HardDrive, p.violet),
            ResourceSourceKind::LocalList | ResourceSourceKind::RemoteRuleset => {
                (IconName::FileText, p.teal)
            }
        };

        let rid_select = r.id.clone();
        let rid_refresh = r.id.clone();
        let rid_retry = r.id.clone();
        let rid_copy = r.id.clone();

        // Compact source sub-label (no redundant "外部规则集"!)
        let source_meta = if r.is_proxy_source() {
            r.type_badge.clone()
        } else {
            let host = r.source_host_tag();
            if let Some(sz) = r.file_size_bytes {
                format!("{host} · {}", format_bytes(sz))
            } else {
                host
            }
        };

        let scale_text = match (r.is_proxy_source(), r.item_count) {
            (true, Some(n)) => format!("{n} 节点"),
            (true, None) => "节点源".to_string(),
            (false, Some(n)) => format!("{} 条", format_compact_count(n)),
            (false, None) => "—".to_string(),
        };

        let primary_policy = r.bound_policies.first().cloned();
        let extra_policy_cnt = r.bound_policies.len().saturating_sub(1);

        let status_pill: AnyElement = match &st {
            ResourceSyncState::Updating => h_flex()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(p.accent_soft)
                .items_center()
                .gap_1()
                .child(spinning_icon(
                    SharedString::from(format!("subs-row-spin-{idx}")),
                    px(11.),
                    p.accent,
                ))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.accent)
                        .child("更新中"),
                )
                .into_any_element(),
            ResourceSyncState::Failed { .. } => h_flex()
                .id(SharedString::from(format!("subs-row-retry-{idx}")))
                .test_support()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(p.danger.opacity(0.14))
                .border_1()
                .border_color(p.danger.opacity(0.35))
                .items_center()
                .gap_1()
                .cursor_pointer()
                .hover(move |s| s.bg(p.danger.opacity(0.22)).border_color(p.danger))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.refresh_single_resource(rid_retry.clone(), cx);
                }))
                .child(
                    Icon::new(IconName::CircleAlert)
                        .size(px(11.))
                        .text_color(p.danger),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.danger)
                        .child("重试"),
                )
                .into_any_element(),
            ResourceSyncState::Stale { days } => h_flex()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(p.warning.opacity(0.15))
                .items_center()
                .gap_1()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size(px(11.))
                        .text_color(p.warning),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.warning)
                        .child(format!("{days}天未更")),
                )
                .into_any_element(),
            ResourceSyncState::Active => h_flex()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(p.success.opacity(0.13))
                .items_center()
                .gap_1()
                .child(color_dot(p.success, px(5.)))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.success)
                        .child("活跃"),
                )
                .into_any_element(),
            ResourceSyncState::Ready => h_flex()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(p.success.opacity(0.12))
                .items_center()
                .gap_1()
                .child(color_dot(p.success, px(5.)))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.success)
                        .child("就绪"),
                )
                .into_any_element(),
        };

        h_flex()
            .id(SharedString::from(format!("subs-row-{idx}")))
            .test_support()
            .w_full()
            .flex_shrink_0()
            .px_3p5()
            .py_1p5()
            .gap_2()
            .items_center()
            .relative()
            .cursor_pointer()
            .when(idx > 0, |el| el.border_t_1().border_color(p.border))
            .when(is_selected, |el| el.bg(p.row_selected))
            .when(!is_selected, |el| el.hover(move |s| s.bg(p.surface_hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_subscription_resource(rid_select.clone(), cx);
            }))
            // Left active bar when selected
            .when(is_selected, |el| {
                el.child(
                    div()
                        .w(px(3.))
                        .h(px(28.))
                        .rounded_full()
                        .bg(p.accent)
                        .absolute()
                        .left(px(3.)),
                )
            })
            // Col 1: Icon + Title + concise source tag
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(26.))
                            .h(px(26.))
                            .rounded_lg()
                            .bg(icon_col.opacity(0.12))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(Icon::new(icon_name).size(px(13.)).text_color(icon_col)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .truncate()
                                    .child(r.title.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .truncate()
                                    .child(source_meta),
                            ),
                    ),
            )
            // Col 2: Scale / Hits
            .child(
                v_flex()
                    .w(px(72.))
                    .flex_shrink_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg)
                            .truncate()
                            .child(scale_text),
                    )
                    .when(r.hit_count > 0, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.accent)
                                .child(format!("{} 命中", r.hit_count)),
                        )
                    }),
            )
            // Col 3: Bound policy badge(s)
            .child(
                h_flex()
                    .w(px(82.))
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .overflow_hidden()
                    .when_some(primary_policy, |el, pol| {
                        let gcol = p.group_color(&pol);
                        el.child(
                            h_flex()
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .bg(gcol.opacity(0.12))
                                .border_1()
                                .border_color(gcol.opacity(0.24))
                                .items_center()
                                .gap_1()
                                .max_w(if extra_policy_cnt > 0 {
                                    px(60.)
                                } else {
                                    px(82.)
                                })
                                .child(color_dot(gcol, px(5.)))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(gcol)
                                        .truncate()
                                        .child(pol),
                                ),
                        )
                        .when(extra_policy_cnt > 0, |e| {
                            e.child(
                                div()
                                    .text_xs()
                                    .text_color(p.fg_muted)
                                    .flex_shrink_0()
                                    .child(format!("+{extra_policy_cnt}")),
                            )
                        })
                    })
                    .when(r.bound_policies.is_empty(), |el| {
                        el.child(div().text_xs().text_color(p.fg_muted).child("未绑定"))
                    }),
            )
            // Col 4: Status pill
            .child(h_flex().w(px(74.)).flex_shrink_0().child(status_pill))
            // Col 5: Relative updated time
            .child(
                div()
                    .w(px(44.))
                    .flex_shrink_0()
                    .text_right()
                    .text_xs()
                    .text_color(p.fg_muted)
                    .child(r.relative_updated_label(now_ts)),
            )
            // Col 6: Per-row quick actions (Single Refresh + Copy URL/Path)
            .child(
                h_flex()
                    .w(px(50.))
                    .flex_shrink_0()
                    .justify_end()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("subs-row-refresh-{idx}")))
                            .test_support()
                            .w(px(24.))
                            .h(px(24.))
                            .rounded_md()
                            .border_1()
                            .border_color(if is_failed {
                                p.danger.opacity(0.45)
                            } else {
                                p.border
                            })
                            .bg(p.surface)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| {
                                s.bg(p.surface_hover).border_color(if is_failed {
                                    p.danger
                                } else {
                                    p.accent
                                })
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.refresh_single_resource(rid_refresh.clone(), cx);
                            }))
                            .child(if is_updating {
                                spinning_icon(
                                    SharedString::from(format!("subs-act-spin-{idx}")),
                                    px(12.),
                                    p.accent,
                                )
                                .into_any_element()
                            } else {
                                Icon::new(IconName::RefreshCw)
                                    .size(px(12.))
                                    .text_color(if is_failed { p.danger } else { p.fg_secondary })
                                    .into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("subs-row-copy-{idx}")))
                            .test_support()
                            .w(px(24.))
                            .h(px(24.))
                            .rounded_md()
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.copy_resource_source(&rid_copy, cx);
                            }))
                            .child(
                                Icon::new(IconName::Copy)
                                    .size(px(12.))
                                    .text_color(p.fg_secondary),
                            ),
                    ),
            )
    }

    fn render_resource_inspector(
        &self,
        p: Palette,
        now_ts: u64,
        r: &ExternalResource,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mono = cx.theme().mono_font_family.clone();
        let st = self.subs.effective_state(r, self.ext_loading);
        let is_updating = matches!(st, ResourceSyncState::Updating);
        let is_masked = self.subs.is_masked_for(&r.id);
        let display_source = r.display_source(is_masked);

        let editing_link = self
            .subs
            .replacement
            .as_ref()
            .is_some_and(|(id, _)| id == &r.id);
        let rid_eye = r.id.clone();
        let rid_copy = r.id.clone();
        let rid_finder = r.id.clone();
        let rid_editor = r.id.clone();
        let rid_update = r.id.clone();
        let rid_retry = r.id.clone();

        let preview = if self.subs.cached_preview_id.as_deref() == Some(r.id.as_str()) {
            self.subs.cached_preview.as_ref()
        } else {
            None
        };
        let sample_domain = preview
            .and_then(|res| res.as_ref().ok())
            .and_then(|pr| pr.sample_domain.clone());

        let policy_pills: Vec<AnyElement> = r
            .bound_policies
            .iter()
            .enumerate()
            .map(|(i, pol)| {
                let gcol = p.group_color(pol);
                let pol_click = pol.clone();
                let is_proxy = r.is_proxy_source();
                let title = r.title.clone();
                h_flex()
                    .id(SharedString::from(format!("insp-pol-{i}")))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(gcol.opacity(0.32))
                    .bg(gcol.opacity(0.11))
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .hover(move |s| s.bg(gcol.opacity(0.20)).border_color(gcol))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if is_proxy {
                            this.jump_to_policy_group(pol_click.clone(), cx);
                        } else {
                            this.jump_to_routes_for_policy(
                                pol_click.clone(),
                                title.clone(),
                                window,
                                cx,
                            );
                        }
                    }))
                    .child(color_dot(gcol, px(6.)))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gcol)
                            .child(pol.clone()),
                    )
                    .into_any_element()
            })
            .collect();

        let primary_btn_label = if is_updating {
            "正在更新…"
        } else if matches!(st, ResourceSyncState::Failed { .. }) {
            "重试更新此资源"
        } else if r.is_local {
            "重新加载本地列表"
        } else if r.is_proxy_source() {
            "立即更新此订阅"
        } else {
            "立即更新此规则集"
        };

        let first_policy = r.bound_policies.first().cloned();
        let is_first_policy_builtin = first_policy
            .as_deref()
            .is_some_and(|g| g == "DIRECT" || g == "REJECT");

        let preview_section = self.render_inspector_preview_section(p, r, preview, &mono, cx);

        div()
            .w(px(312.))
            .flex_shrink_0()
            .h_full()
            .child(animated_panel(
                SharedString::from(format!("subs-insp-{}", self.subs.select_seq)),
                card(p)
                    .h_full()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    // Inspector Header
                    .child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_3()
                            .py_2p5()
                            .justify_between()
                            .items_start()
                            .gap_2()
                            .bg(p.surface_subtle)
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(r.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .truncate()
                                            .child(r.kind_subtitle.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .id("subs-close-inspector")
                                    .test_support()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(p.border)
                                    .bg(p.surface)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.subs.replacement = None;
                                        this.subs.inspector_open = false;
                                        cx.notify();
                                    }))
                                    .child(
                                        Icon::new(IconName::ChevronRight)
                                            .size(px(13.))
                                            .text_color(p.fg_muted),
                                    ),
                            ),
                    )
                    // Inspector Scrollable Body
                    .child(
                        div()
                            .id("subs-inspector-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(
                                v_flex()
                                    .w_full()
                                    .flex_shrink_0()
                                    .p_3()
                                    .gap_2p5()
                                    // Conditional Failed / Stale banner (compact!)
                                    .when_some(
                                        match &st {
                                            _ if editing_link => None,
                                            ResourceSyncState::Failed { message } => {
                                                Some((true, message.clone()))
                                            }
                                            ResourceSyncState::Stale { days } => {
                                                Some((false, format!("已 {days} 天未更新，建议同步")))
                                            }
                                            _ => None,
                                        },
                                        |el, (is_err, msg)| {
                                            let col = if is_err { p.danger } else { p.warning };
                                            el.child(
                                                v_flex()
                                                    .w_full()
                                                    .px_2p5()
                                                    .py_1p5()
                                                    .gap_1()
                                                    .rounded_lg()
                                                    .bg(col.opacity(0.11))
                                                    .border_1()
                                                    .border_color(col.opacity(0.32))
                                                    .child(
                                                        h_flex()
                                                            .items_center()
                                                            .justify_between()
                                                            .gap_2()
                                                            .child(
                                                                h_flex()
                                                                    .items_center()
                                                                    .gap_1p5()
                                                                    .min_w_0()
                                                                    .flex_1()
                                                                    .child(
                                                                        Icon::new(if is_err {
                                                                            IconName::CircleAlert
                                                                        } else {
                                                                            IconName::TriangleAlert
                                                                        })
                                                                        .size(px(12.))
                                                                        .text_color(col),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .text_xs()
                                                                            .font_weight(
                                                                                FontWeight::MEDIUM,
                                                                            )
                                                                            .text_color(col)
                                                                            .truncate()
                                                                            .child(if is_err {
                                                                                "更新异常".to_string()
                                                                            } else {
                                                                                msg.clone()
                                                                            }),
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .id("insp-banner-retry")
                                                                    .test_support()
                                                                    .px_2()
                                                                    .py_0p5()
                                                                    .rounded_md()
                                                                    .bg(col)
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(p.accent_fg)
                                                                    .flex_shrink_0()
                                                                    .cursor_pointer()
                                                                    .on_click(cx.listener(
                                                                        move |this, _, _, cx| {
                                                                            this.refresh_single_resource(
                                                                                rid_retry.clone(),
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ))
                                                                    .child(if is_err {
                                                                        "重试"
                                                                    } else {
                                                                        "更新"
                                                                    }),
                                                            ),
                                                    )
                                                    .when(is_err, |e| {
                                                        e.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(col)
                                                                .whitespace_normal()
                                                                .child(msg),
                                                        )
                                                    }),
                                            )
                                        },
                                    )
                                    // Section 1: Source URL / Local Path + Copy / Eye / Finder / Editor
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .gap_1p5()
                                            .child(
                                                h_flex()
                                                    .justify_between()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(p.fg_secondary)
                                                            .child(if r.is_local {
                                                                "本地文件路径"
                                                            } else if r.is_proxy_source() {
                                                                "订阅链接"
                                                            } else {
                                                                "规则集链接"
                                                            }),
                                                    )
                                                    .when(!r.is_local, |el| {
                                                        el.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(if is_masked {
                                                                    p.fg_muted
                                                                } else {
                                                                    p.warning
                                                                })
                                                                .child(if is_masked {
                                                                    "隐私已隐藏"
                                                                } else {
                                                                    "明文显示中"
                                                                }),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                h_flex()
                                                    .w_full()
                                                    .px_2p5()
                                                    .py_1p5()
                                                    .gap_1()
                                                    .rounded_lg()
                                                    .bg(p.surface_subtle)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .font_family(mono.clone())
                                                            .text_xs()
                                                            .text_color(p.fg_secondary)
                                                            .when(is_masked, |e| e.truncate())
                                                            .when(!is_masked, |e| {
                                                                e.whitespace_normal()
                                                            })
                                                            .child(display_source),
                                                    )
                                                    .when(!r.is_local, |el| {
                                                        el.child(
                                                            div()
                                                                .id("insp-toggle-eye")
                                                                .test_support()
                                                                .w(px(24.))
                                                                .h(px(24.))
                                                                .rounded_md()
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .flex_shrink_0()
                                                                .cursor_pointer()
                                                                .hover(move |s| {
                                                                    s.bg(p.surface_hover)
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.toggle_single_link_visibility(
                                                                            rid_eye.clone(),
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    Icon::new(if is_masked {
                                                                        IconName::Eye
                                                                    } else {
                                                                        IconName::EyeOff
                                                                    })
                                                                    .size(px(13.))
                                                                    .text_color(p.fg_muted),
                                                                ),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .id("insp-copy-source")
                                                            .test_support()
                                                            .w(px(24.))
                                                            .h(px(24.))
                                                            .rounded_md()
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .flex_shrink_0()
                                                            .cursor_pointer()
                                                            .hover(move |s| s.bg(p.surface_hover))
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.copy_resource_source(
                                                                        &rid_copy, cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(
                                                                Icon::new(IconName::Copy)
                                                                    .size(px(13.))
                                                                    .text_color(p.fg_muted),
                                                            ),
                                                    ),
                                            )
                                            .when(r.source_kind == ResourceSourceKind::Include && !r.is_local, |el| {
                                                el.child(self.replacement_control(r, p, cx))
                                            })
                                            // Primary Single-Resource Update Button
                                            .child(
                                                h_flex()
                                                    .id("insp-update-one")
                                                    .test_support()
                                                    .when(editing_link, |el| el.hidden())
                                                    .w_full()
                                                    .py_2()
                                                    .rounded_lg()
                                                    .justify_center()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.accent_fg)
                                                    .cursor_pointer()
                                                    .when(
                                                        matches!(
                                                            st,
                                                            ResourceSyncState::Failed { .. }
                                                        ),
                                                        |el| {
                                                            el.bg(p.danger).hover(move |s| {
                                                                s.bg(p.danger.opacity(0.88))
                                                            })
                                                        },
                                                    )
                                                    .when(
                                                        !matches!(
                                                            st,
                                                            ResourceSyncState::Failed { .. }
                                                        ),
                                                        |el| {
                                                            el.bg(p.primary_bg())
                                                                .shadow(p.accent_shadows())
                                                                .hover(move |s| {
                                                                    s.bg(p.primary_bg_hover())
                                                                })
                                                        },
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.refresh_single_resource(
                                                            rid_update.clone(),
                                                            cx,
                                                        );
                                                    }))
                                                    .when(is_updating, |el| {
                                                        el.child(spinning_icon(
                                                            "insp-btn-spin",
                                                            px(13.),
                                                            p.accent_fg,
                                                        ))
                                                    })
                                                    .when(!is_updating, |el| {
                                                        el.child(
                                                            Icon::new(IconName::RefreshCw)
                                                                .size(px(13.))
                                                                .text_color(p.accent_fg),
                                                        )
                                                    })
                                                    .child(primary_btn_label),
                                            )
                                            // Local / Cached File Open Actions (Finder + Editor)
                                            .when(r.local_file_path.is_some(), |el| {
                                                el.child(
                                                    h_flex()
                                                        .w_full()
                                                        .gap_2()
                                                        .child(
                                                            h_flex()
                                                                .id("insp-open-finder")
                                                                .test_support()
                                                                .flex_1()
                                                                .py_1p5()
                                                                .rounded_lg()
                                                                .border_1()
                                                                .border_color(p.border_strong)
                                                                .bg(p.surface)
                                                                .justify_center()
                                                                .items_center()
                                                                .gap_1p5()
                                                                .text_xs()
                                                                .text_color(p.fg)
                                                                .cursor_pointer()
                                                                .hover(move |s| {
                                                                    s.bg(p.surface_hover)
                                                                        .border_color(p.accent)
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.reveal_resource_file(
                                                                            &rid_finder, cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    Icon::new(IconName::FolderOpen)
                                                                        .size(px(12.))
                                                                        .text_color(p.fg_muted),
                                                                )
                                                                .child(format!(
                                                                    "{}显示",
                                                                    crate::platform::file_manager_name()
                                                                )),
                                                        )
                                                        .child(
                                                            h_flex()
                                                                .id("insp-open-editor")
                                                                .test_support()
                                                                .flex_1()
                                                                .py_1p5()
                                                                .rounded_lg()
                                                                .border_1()
                                                                .border_color(p.border_strong)
                                                                .bg(p.surface)
                                                                .justify_center()
                                                                .items_center()
                                                                .gap_1p5()
                                                                .text_xs()
                                                                .text_color(p.fg)
                                                                .cursor_pointer()
                                                                .hover(move |s| {
                                                                    s.bg(p.surface_hover)
                                                                        .border_color(p.accent)
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.open_resource_file(
                                                                            &rid_editor, cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    Icon::new(
                                                                        IconName::ExternalLink,
                                                                    )
                                                                    .size(px(12.))
                                                                    .text_color(p.fg_muted),
                                                                )
                                                                .child("编辑器打开"),
                                                        ),
                                                )
                                            }),
                                    )
                                    // Section 2: Business Associations (Policy Groups & Route Navigation)
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .pt_2()
                                            .border_t_1()
                                            .border_color(p.border)
                                            .gap_1p5()
                                            .child(
                                                h_flex()
                                                    .justify_between()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(p.fg_secondary)
                                                            .child(if r.is_proxy_source() {
                                                                "引用策略组"
                                                            } else {
                                                                "绑定策略与路由联动"
                                                            }),
                                                    )
                                                    .when_some(r.rule_order, |el, ord| {
                                                        el.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(p.fg_muted)
                                                                .child(format!("规则序 #{ord}")),
                                                        )
                                                    }),
                                            )
                                            .child(if policy_pills.is_empty() {
                                                div()
                                                    .text_xs()
                                                    .text_color(p.fg_muted)
                                                    .child("当前配置未直接关联到策略组")
                                                    .into_any_element()
                                            } else {
                                                h_flex()
                                                    .flex_wrap()
                                                    .gap_1p5()
                                                    .children(policy_pills)
                                                    .into_any_element()
                                            })
                                            .when(!r.rule_flags.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(p.fg_muted)
                                                        .child(format!("规则参数：{}", r.rule_flags)),
                                                )
                                            })
                                            .when(!r.is_proxy_source(), |el| {
                                                let pol_route = first_policy.clone();
                                                let pol_grp = first_policy.clone();
                                                let title_r = r.title.clone();
                                                let title_d = r.title.clone();
                                                el.child(
                                                    h_flex()
                                                        .flex_wrap()
                                                        .gap_1p5()
                                                        .when_some(pol_route, |e, pol| {
                                                            e.child(
                                                                h_flex()
                                                                    .id("insp-jump-routes")
                                                                    .test_support()
                                                                    .px_2()
                                                                    .py_1()
                                                                    .rounded_lg()
                                                                    .border_1()
                                                                    .border_color(p.border_strong)
                                                                    .bg(p.surface_subtle)
                                                                    .items_center()
                                                                    .gap_1()
                                                                    .text_xs()
                                                                    .text_color(p.fg)
                                                                    .cursor_pointer()
                                                                    .hover(move |s| {
                                                                        s.bg(p.surface_hover)
                                                                            .border_color(p.accent)
                                                                    })
                                                                    .on_click(cx.listener(
                                                                        move |this, _, window, cx| {
                                                                            this.jump_to_routes_for_policy(
                                                                                pol.clone(),
                                                                                title_r.clone(),
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ))
                                                                    .child(
                                                                        Icon::new(IconName::Network)
                                                                            .size(px(11.))
                                                                            .text_color(p.accent),
                                                                    )
                                                                    .child("路由定位"),
                                                            )
                                                        })
                                                        .when_some(
                                                            if is_first_policy_builtin {
                                                                None
                                                            } else {
                                                                pol_grp
                                                            },
                                                            |e, pol| {
                                                                e.child(
                                                                    h_flex()
                                                                        .id("insp-jump-group")
                                                                        .test_support()
                                                                        .px_2()
                                                                        .py_1()
                                                                        .rounded_lg()
                                                                        .border_1()
                                                                        .border_color(
                                                                            p.border_strong,
                                                                        )
                                                                        .bg(p.surface_subtle)
                                                                        .items_center()
                                                                        .gap_1()
                                                                        .text_xs()
                                                                        .text_color(p.fg)
                                                                        .cursor_pointer()
                                                                        .hover(move |s| {
                                                                            s.bg(p.surface_hover)
                                                                                .border_color(
                                                                                    p.accent,
                                                                                )
                                                                        })
                                                                        .on_click(cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                this.jump_to_policy_group(
                                                                                    pol.clone(),
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        ))
                                                                        .child(
                                                                            Icon::new(
                                                                                IconName::LayoutDashboard,
                                                                            )
                                                                            .size(px(11.))
                                                                            .text_color(p.violet),
                                                                        )
                                                                        .child("策略组"),
                                                                )
                                                            },
                                                        )
                                                        .when_some(sample_domain, |e, dom| {
                                                            e.child(
                                                                h_flex()
                                                                    .id("insp-diag-sample")
                                                                    .test_support()
                                                                    .px_2()
                                                                    .py_1()
                                                                    .rounded_lg()
                                                                    .border_1()
                                                                    .border_color(p.border_strong)
                                                                    .bg(p.surface_subtle)
                                                                    .items_center()
                                                                    .gap_1()
                                                                    .text_xs()
                                                                    .text_color(p.fg)
                                                                    .cursor_pointer()
                                                                    .hover(move |s| {
                                                                        s.bg(p.surface_hover)
                                                                            .border_color(p.teal)
                                                                    })
                                                                    .on_click(cx.listener(
                                                                        move |this, _, window, cx| {
                                                                            this.jump_diagnose_sample(
                                                                                dom.clone(),
                                                                                title_d.clone(),
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ))
                                                                    .child(
                                                                        Icon::new(
                                                                            IconName::Inspector,
                                                                        )
                                                                        .size(px(11.))
                                                                        .text_color(p.teal),
                                                                    )
                                                                    .child("诊断示例"),
                                                            )
                                                        }),
                                                )
                                            }),
                                    )
                                    // Section 3: Nodes or Rules Content Preview
                                    .child(preview_section)
                                    // Section 4: Sync Metadata Footer
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .pt_2p5()
                                            .border_t_1()
                                            .border_color(p.border)
                                            .gap_1()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .child(format!(
                                                "上次更新：{} ({})",
                                                r.updated_at_full,
                                                r.relative_updated_label(now_ts)
                                            ))
                                            .when_some(r.file_size_bytes, |el, sz| {
                                                el.child(format!("文件体积：{}", format_bytes(sz)))
                                            })
                                            .when_some(r.from_module.clone(), |el, m| {
                                                el.child(format!("来源模块：{m}"))
                                            }),
                                    ),
                            ),
                    ),
            ))
    }

    fn render_inspector_preview_section(
        &self,
        p: Palette,
        r: &ExternalResource,
        preview: Option<&Result<ResourceContentPreview, String>>,
        mono: &SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if r.is_proxy_source() {
            let node_count = r.nodes.len();
            let first_group = r.bound_policies.first().cloned();
            let is_structured = self.subs.preview_tab == InspectorPreviewTab::Structured;

            let header = h_flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.fg_secondary)
                        .child(format!("可用节点预览 ({node_count})")),
                )
                .child(
                    h_flex()
                        .p_0p5()
                        .rounded_md()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .gap_0p5()
                        .child(
                            div()
                                .id("insp-tab-nodes")
                                .test_support()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .cursor_pointer()
                                .when(is_structured, |el| {
                                    el.bg(p.surface)
                                        .text_color(p.fg)
                                        .font_weight(FontWeight::MEDIUM)
                                })
                                .when(!is_structured, |el| el.text_color(p.fg_muted))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.subs.preview_tab = InspectorPreviewTab::Structured;
                                    cx.notify();
                                }))
                                .child("节点"),
                        )
                        .child(
                            div()
                                .id("insp-tab-raw")
                                .test_support()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .cursor_pointer()
                                .when(!is_structured, |el| {
                                    el.bg(p.surface)
                                        .text_color(p.fg)
                                        .font_weight(FontWeight::MEDIUM)
                                })
                                .when(is_structured, |el| el.text_color(p.fg_muted))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.subs.preview_tab = InspectorPreviewTab::RawFile;
                                    if let Some(sel) = this.current_selected_resource().cloned() {
                                        this.subs.ensure_preview_loaded(&sel);
                                    }
                                    cx.notify();
                                }))
                                .child("文件"),
                        ),
                );

            let body: AnyElement = if is_structured {
                if r.nodes.is_empty() {
                    div()
                        .w_full()
                        .p_3()
                        .rounded_lg()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .text_xs()
                        .text_color(p.fg_muted)
                        .child("未从本地缓存解析到节点，可前往策略组查看或点击上方更新")
                        .into_any_element()
                } else {
                    let limit = if self.subs.show_all_nodes { 120 } else { 8 };
                    let node_rows: Vec<AnyElement> = r
                        .nodes
                        .iter()
                        .take(limit)
                        .enumerate()
                        .map(|(i, n)| {
                            let is_active = !n.active_in_groups.is_empty();
                            h_flex()
                                .w_full()
                                .px_2p5()
                                .py_1p5()
                                .justify_between()
                                .items_center()
                                .gap_2()
                                .when(i > 0, |el| el.border_t_1().border_color(p.border))
                                .when(is_active, |el| el.bg(p.success.opacity(0.08)))
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap_1p5()
                                        .when(is_active, |el| {
                                            el.child(color_dot(p.success, px(5.)))
                                        })
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(if is_active {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if is_active {
                                                    p.success
                                                } else {
                                                    p.fg
                                                })
                                                .truncate()
                                                .child(n.name.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_md()
                                        .bg(p.surface)
                                        .border_1()
                                        .border_color(p.border)
                                        .text_xs()
                                        .text_color(p.fg_muted)
                                        .flex_shrink_0()
                                        .child(n.protocol.clone()),
                                )
                                .into_any_element()
                        })
                        .collect();

                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(
                            v_flex()
                                .w_full()
                                .rounded_lg()
                                .bg(p.surface_subtle)
                                .border_1()
                                .border_color(p.border)
                                .overflow_hidden()
                                .children(node_rows),
                        )
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .when(node_count > 8, |el| {
                                    el.child(
                                        div()
                                            .id("insp-toggle-all-nodes")
                                            .test_support()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.accent)
                                            .cursor_pointer()
                                            .hover(move |s| s.text_color(p.accent_hover))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.subs.show_all_nodes =
                                                    !this.subs.show_all_nodes;
                                                cx.notify();
                                            }))
                                            .child(if self.subs.show_all_nodes {
                                                "收起节点列表".to_string()
                                            } else {
                                                format!("查看全部 {node_count} 个节点")
                                            }),
                                    )
                                })
                                .when_some(first_group, |el, gid| {
                                    el.child(
                                        div()
                                            .id("insp-nodes-go-group")
                                            .test_support()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .cursor_pointer()
                                            .hover(move |s| s.text_color(p.accent))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.jump_to_policy_group(gid.clone(), cx);
                                            }))
                                            .child("前往策略组测速 →"),
                                    )
                                }),
                        )
                        .into_any_element()
                }
            } else {
                self.render_code_preview_box(p, preview, mono, cx)
            };

            return v_flex()
                .w_full()
                .pt_2p5()
                .border_t_1()
                .border_color(p.border)
                .gap_2()
                .child(header)
                .child(body)
                .into_any_element();
        }

        // RuleSet content preview
        let rule_cnt_str = r
            .item_count
            .map(|n| format!("{} 条", format_compact_count(n)))
            .unwrap_or_else(|| "缓存预览".to_string());

        let breakdown_chips: Vec<AnyElement> = preview
            .and_then(|res| res.as_ref().ok())
            .map(|pr| {
                pr.type_breakdown
                    .iter()
                    .map(|(k, v)| {
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .bg(p.surface_subtle)
                            .border_1()
                            .border_color(p.border)
                            .text_xs()
                            .text_color(p.fg_secondary)
                            .child(format!("{k} {}", format_compact_count(*v)))
                            .into_any_element()
                    })
                    .collect()
            })
            .unwrap_or_default();

        v_flex()
            .w_full()
            .pt_2p5()
            .border_t_1()
            .border_color(p.border)
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg_secondary)
                            .child(format!("规则内容预览 ({rule_cnt_str})")),
                    )
                    .when(r.hit_count > 0, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.accent)
                                .child(format!("{} 次命中", r.hit_count)),
                        )
                    }),
            )
            .when(!breakdown_chips.is_empty(), |el| {
                el.child(h_flex().flex_wrap().gap_1().children(breakdown_chips))
            })
            .child(self.render_code_preview_box(p, preview, mono, cx))
            .into_any_element()
    }

    fn render_code_preview_box(
        &self,
        p: Palette,
        preview: Option<&Result<ResourceContentPreview, String>>,
        mono: &SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match preview {
            Some(Ok(pr)) => {
                let rows: Vec<AnyElement> = pr
                    .preview_lines
                    .iter()
                    .enumerate()
                    .map(|(idx, line)| {
                        let trimmed = line.trim_start();
                        let col = if trimmed.starts_with('#') || trimmed.starts_with("//") {
                            p.fg_muted
                        } else if trimmed.starts_with('[') {
                            p.accent
                        } else {
                            p.fg_secondary
                        };
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(22.))
                                    .flex_shrink_0()
                                    .text_right()
                                    .text_color(p.fg_muted.opacity(0.5))
                                    .child(format!("{}", idx + 1)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(col)
                                    .child(line.clone()),
                            )
                            .into_any_element()
                    })
                    .collect();

                let has_more = pr.total_lines > pr.preview_lines.len();
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .id("insp-code-scroll")
                            .w_full()
                            .max_h(if self.subs.preview_expanded {
                                px(380.)
                            } else {
                                px(196.)
                            })
                            .rounded_lg()
                            .bg(p.canvas)
                            .border_1()
                            .border_color(p.border)
                            .overflow_y_scrollbar()
                            .child(
                                v_flex()
                                    .w_full()
                                    .flex_shrink_0()
                                    .p_2()
                                    .gap_0p5()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .children(rows),
                            ),
                    )
                    .when(has_more || self.subs.preview_expanded, |el| {
                        el.child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(div().text_xs().text_color(p.fg_muted).child(format!(
                                    "显示前 {} / {} 行",
                                    pr.preview_lines.len(),
                                    pr.total_lines
                                )))
                                .child(
                                    div()
                                        .id("insp-toggle-preview-more")
                                        .test_support()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.accent)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.subs.preview_expanded =
                                                !this.subs.preview_expanded;
                                            if let Some(sel) =
                                                this.current_selected_resource().cloned()
                                            {
                                                this.subs.ensure_preview_loaded(&sel);
                                            }
                                            cx.notify();
                                        }))
                                        .child(if self.subs.preview_expanded {
                                            "收起"
                                        } else {
                                            "展开更多"
                                        }),
                                ),
                        )
                    })
                    .into_any_element()
            }
            Some(Err(err)) => div()
                .w_full()
                .p_3()
                .rounded_lg()
                .bg(p.surface_subtle)
                .border_1()
                .border_color(p.border)
                .text_xs()
                .text_color(p.fg_muted)
                .child(err.clone())
                .into_any_element(),
            None => div()
                .w_full()
                .p_3()
                .rounded_lg()
                .bg(p.surface_subtle)
                .border_1()
                .border_color(p.border)
                .text_xs()
                .text_color(p.fg_muted)
                .child("选择资源后自动加载预览")
                .into_any_element(),
        }
    }
}

fn state_color(st: &ResourceSyncState, p: Palette) -> Hsla {
    match st {
        ResourceSyncState::Ready | ResourceSyncState::Active => p.success,
        ResourceSyncState::Updating => p.accent,
        ResourceSyncState::Stale { .. } => p.warning,
        ResourceSyncState::Failed { .. } => p.danger,
    }
}

#[cfg(test)]
mod tests {
    use super::ResourceSort;

    #[::core::prelude::v1::test]
    fn sort_cycle_covers_all_modes() {
        let s = ResourceSort::Default;
        assert_eq!(s.next(), ResourceSort::HitsDesc);
        assert_eq!(s.next().next(), ResourceSort::SizeDesc);
        assert_eq!(s.next().next().next(), ResourceSort::UpdatedDesc);
        assert_eq!(s.next().next().next().next(), ResourceSort::Default);
    }
}
