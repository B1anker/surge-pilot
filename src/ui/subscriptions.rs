use super::style::{Palette, animated_panel, card, color_dot, spinning_icon};
use super::*;
use crate::surge::{
    DeferredSubscription, ExternalResource, ResourceContentPreview, ResourceSourceKind,
    ResourceSyncState, apply_deferred_subscription_change, format_bytes, format_compact_count,
    format_masked_source_url, list_deferred_subscriptions, load_resource_preview, now_unix_secs,
    open_in_editor, reveal_in_finder,
};
use std::collections::{HashMap, HashSet};

mod inspector;
mod overview;
mod table;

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
        let resources = Self::services(cx).resources;
        let task = cx.background_executor().spawn(async move {
            let result = resources.update_resources(resource.as_ref(), &profile, &groups);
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
        let services = Self::services(cx);
        let task = cx.background_executor().spawn(async move {
            let result = candidate.replace_subscription(&old, &new).map(|_| {
                candidate.groups = services.routing.list_policy_groups();
                let list = services
                    .resources
                    .fetch_resources(&candidate.active_profile_name, &candidate.groups);
                let selected = list
                    .iter()
                    .find(|r| r.source_kind == ResourceSourceKind::Include && r.raw_source == new)
                    .map(|r| r.id.clone());
                (list, selected)
            });
            (candidate, result, services.backups.list_backups())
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
                    .child(format!(
                        "确认后将备份主配置，替换此链接并重载 {}。",
                        Self::services(cx).capabilities.backend_name
                    )),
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
        self.routes.filter_group_id = Some(policy.clone());
        self.routes.kind_filter = RuleKindFilter::All;
        self.routes.search_input
            .update(cx, |inp, cx| inp.set_value("", window, cx));
        self.switch_view(ActiveView::Routes, cx);
        self.set_status(
            format!("已切换至路由规则并筛选策略「{policy}」（关联自 {source_title}）"),
            false,
            cx,
        );
    }

    fn jump_to_policy_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        self.groups.expanded_nodes = Some(group_id.clone());
        self.groups.expand_seq = self.groups.expand_seq.wrapping_add(1);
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
        self.diag.input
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
                let services = Self::services(cx);
                app.busy = false;
                app.subs.deferred_busy = false;
                app.backups = services.backups.list_backups();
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
                        app.external_resources = services.resources.fetch_resources(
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
