use super::*;

impl SurgePilotApp {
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


    pub(in crate::ui) fn render_dns(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
        let median_pill = self.traffic.dns_latency.as_ref().map(|r| r.median_ms);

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
                                                let next = SurgePilotApp::services(cx).hosts.load_hosts();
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
                        el.when_some(self.traffic.dns_latency.as_ref(), |el, report| {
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
                                                    .appear_key(self.traffic.telemetry_seq),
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
