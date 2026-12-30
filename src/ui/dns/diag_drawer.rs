use super::*;

impl SurgePilotApp {
    pub(super) fn render_dns_diagnosis_drawer(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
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

}
