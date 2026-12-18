use super::style::{
    Palette, animated_panel, breathing_dot, card, color_dot, policy_badge, spinning_icon,
    spring_chevron, spring_disclosure_arrow,
};
use super::*;
use crate::surge::{HostTrafficStat, HourlyTrafficPoint, PolicyTrafficStat};
use gpui_kit::component::{
    chart::{AreaChart, BarChart, PieChart},
    plot::shape::BarAlignment,
};

fn short_policy_label(name: &str, max_chars: usize) -> String {
    let clean = name.split('丨').next().unwrap_or(name).trim();
    if clean.chars().count() <= max_chars {
        clean.to_string()
    } else {
        let mut s: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

#[derive(Clone)]
struct DonutSlice {
    label: SharedString,
    short_label: SharedString,
    bytes: u64,
    mb: f32,
    pct: f32,
    color: Hsla,
}

#[derive(Clone)]
struct GroupBarDatum {
    label: SharedString,
    full_name: SharedString,
    value: f64,
    value_text: SharedString,
    pct: f64,
    color: Hsla,
}

#[derive(Clone)]
struct TrendPoint {
    label: String,
    tooltip_title: String,
    direct_bytes: u64,
    proxied_bytes: u64,
}

#[derive(Clone)]
struct MonthlyAppBar {
    short_name: SharedString,
    full_name: SharedString,
    mb: f64,
    value_text: SharedString,
    tooltip_detail: SharedString,
    color: Hsla,
}

fn short_app_bar_label(name: &str) -> String {
    let cleaned = name
        .strip_prefix("Google ")
        .unwrap_or(name)
        .strip_suffix(".exe")
        .unwrap_or(name.strip_prefix("Google ").unwrap_or(name))
        .trim();
    if cleaned.chars().count() <= 9 {
        cleaned.to_string()
    } else {
        let mut s: String = cleaned.chars().take(8).collect();
        s.push('…');
        s
    }
}

struct TrafficAppRow {
    process: String,
    down_bytes: u64,
    up_bytes: u64,
    hosts: Vec<HostTrafficStat>,
    total_hits: usize,
    host_period_note: &'static str,
}

fn find_hosts_for_process<'a>(
    list: &'a [AppTrafficGroup],
    process: &str,
) -> Option<&'a AppTrafficGroup> {
    let target_disp = display_process_name(process);
    let target_rule = rule_process_value(process);
    list.iter()
        .find(|g| g.process.eq_ignore_ascii_case(process))
        .or_else(|| {
            list.iter().find(|g| {
                rule_process_value(&g.process).eq_ignore_ascii_case(&target_rule)
                    || display_process_name(&g.process).eq_ignore_ascii_case(&target_disp)
            })
        })
}

impl SurgePilotApp {
    // -------------------------------------------------------------------------
    // View 2: Live Traffic (KPIs + AreaChart w/ ECharts dataZoom + Collapsible Apps)
    // -------------------------------------------------------------------------
    pub(super) fn render_live_traffic_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let mono = cx.theme().mono_font_family.clone();

        let mut quick_groups: Vec<PolicyGroup> = self
            .workspace
            .groups
            .iter()
            .filter(|g| g.id != "REJECT" && g.id != "DNS Relay" && g.id != "DIRECT")
            .take(4)
            .cloned()
            .collect();
        if let Some(direct) = self.workspace.groups.iter().find(|g| g.id == "DIRECT") {
            quick_groups.push(direct.clone());
        }

        let is_month_mode = self.traffic_preset_override == Some(TrafficWindow::ThisMonth);
        let full_hours: Vec<HourlyTrafficPoint> = self
            .hourly_traffic
            .as_ref()
            .map(|h| h.hours.clone())
            .unwrap_or_default();
        let hourly_slice = if !is_month_mode {
            self.hourly_traffic
                .as_ref()
                .and_then(|h| h.slice_by_fraction(self.zoom_start, self.zoom_end))
        } else {
            None
        };

        // Determine active Surge traffic-stat window (for exact policy & per-app breakdowns)
        let active_stat_window: Option<TrafficWindow> =
            if let Some(preset) = self.traffic_preset_override {
                Some(preset)
            } else if let Some((_, ref slice_sum)) = hourly_slice {
                slice_sum.matched_window
            } else {
                Some(TrafficWindow::Today)
            };
        let is_historical_slice = !is_month_mode
            && hourly_slice
                .as_ref()
                .is_some_and(|(_, s)| !s.is_full_day && !s.ends_at_latest);

        let range_title = if is_month_mode {
            "本月累计".to_string()
        } else if let Some(preset) = self.traffic_preset_override {
            preset.title_label().to_string()
        } else if let Some((_, ref s)) = hourly_slice {
            if s.is_full_day {
                "今日累计".to_string()
            } else {
                format!("{}–{}", s.start_hour, s.end_hour)
            }
        } else {
            "今日累计".to_string()
        };

        let range_short = if is_month_mode {
            "本月".to_string()
        } else if let Some(preset) = self.traffic_preset_override {
            preset.short_label().to_string()
        } else if let Some((_, ref s)) = hourly_slice {
            if s.is_full_day {
                "今日".to_string()
            } else {
                format!("{}–{}", s.start_hour, s.end_hour)
            }
        } else {
            "今日".to_string()
        };

        // Build per-app traffic rows synchronized to the active Surge window
        let app_window = active_stat_window.unwrap_or(TrafficWindow::Today);
        let (app_rows, scope_app_count, scope_total_bytes): (Vec<TrafficAppRow>, usize, u64) =
            if !self.traffic_stat_db.is_empty() {
                let (procs, count, total_b) = self.traffic_stat_db.top_processes(app_window, 24);
                let rows = procs
                    .into_iter()
                    .map(|(process, pair)| {
                        let (hosts, total_hits, note) = match app_window {
                            TrafficWindow::ThisMonth => {
                                if let Some(g) =
                                    find_hosts_for_process(&self.process_breakdown.month, &process)
                                {
                                    (g.hosts.clone(), g.total_hits, "本月域名明细")
                                } else if let Some(g) =
                                    find_hosts_for_process(&self.process_breakdown.today, &process)
                                {
                                    (g.hosts.clone(), g.total_hits, "今日域名明细")
                                } else {
                                    (Vec::new(), 0, "暂无域名明细")
                                }
                            }
                            TrafficWindow::M5 | TrafficWindow::M15 | TrafficWindow::M60 => {
                                if let Some(g) =
                                    find_hosts_for_process(&self.live_traffic, &process)
                                {
                                    (g.hosts.clone(), g.total_hits, "近期连接明细")
                                } else if let Some(g) =
                                    find_hosts_for_process(&self.process_breakdown.today, &process)
                                {
                                    (g.hosts.clone(), g.total_hits, "今日域名参考")
                                } else {
                                    (Vec::new(), 0, "暂无域名明细")
                                }
                            }
                            _ => {
                                if let Some(g) =
                                    find_hosts_for_process(&self.process_breakdown.today, &process)
                                {
                                    (g.hosts.clone(), g.total_hits, "今日域名明细")
                                } else if let Some(g) =
                                    find_hosts_for_process(&self.live_traffic, &process)
                                {
                                    (g.hosts.clone(), g.total_hits, "近期连接明细")
                                } else {
                                    (Vec::new(), 0, "暂无域名明细")
                                }
                            }
                        };
                        TrafficAppRow {
                            process,
                            down_bytes: pair.down,
                            up_bytes: pair.up,
                            hosts,
                            total_hits,
                            host_period_note: note,
                        }
                    })
                    .collect();
                (rows, count, total_b)
            } else if !self.process_breakdown.today.is_empty() {
                let rows = self
                    .process_breakdown
                    .today
                    .iter()
                    .map(|g| TrafficAppRow {
                        process: g.process.clone(),
                        down_bytes: g.down_bytes,
                        up_bytes: g.up_bytes,
                        hosts: g.hosts.clone(),
                        total_hits: g.total_hits,
                        host_period_note: "今日域名明细",
                    })
                    .collect();
                (
                    rows,
                    self.process_breakdown.today_app_count,
                    self.process_breakdown.today_total_bytes,
                )
            } else {
                let sum: u64 = self.live_traffic.iter().map(|a| a.total_bytes()).sum();
                let rows = self
                    .live_traffic
                    .iter()
                    .map(|g| TrafficAppRow {
                        process: g.process.clone(),
                        down_bytes: g.down_bytes,
                        up_bytes: g.up_bytes,
                        hosts: g.hosts.clone(),
                        total_hits: g.total_hits,
                        host_period_note: "近期连接明细",
                    })
                    .collect();
                (rows, self.live_traffic.len(), sum)
            };

        let max_app_bytes = app_rows
            .iter()
            .map(|a| a.down_bytes.saturating_add(a.up_bytes))
            .max()
            .unwrap_or(1)
            .max(1);

        // ---------------------------------------------------------------------
        // Top 4 Telemetry KPI Cards (all synchronized to the selected time range)
        // ---------------------------------------------------------------------
        let (down_rate_str, up_rate_str) = if let Some(ref ts) = self.traffic_summary {
            (format_rate(ts.down_rate_bps), format_rate(ts.up_rate_bps))
        } else {
            ("—".to_string(), "—".to_string())
        };

        // KPI 2: Selected Time-Range Total Traffic
        let today_full_bytes = self
            .hourly_traffic
            .as_ref()
            .map(|h| h.total_today_bytes())
            .unwrap_or_else(|| {
                self.traffic_stat_db
                    .global_pair(TrafficWindow::Today)
                    .total()
            })
            .max(1);

        let (kpi2_title, kpi2_tag, kpi2_total_str, kpi2_split_str) = if is_month_mode {
            let pair = self.traffic_stat_db.global_pair(TrafficWindow::ThisMonth);
            let all_time = self
                .traffic_stat_db
                .global
                .total_down
                .saturating_add(self.traffic_stat_db.global.total_up);
            (
                "本月累计总流量".to_string(),
                if all_time > 0 {
                    format!("历史总计 {}", format_bytes(all_time))
                } else {
                    String::new()
                },
                format_bytes(pair.total()),
                format!(
                    "↓ {} · ↑ {}",
                    format_bytes(pair.down),
                    format_bytes(pair.up)
                ),
            )
        } else if let Some((_, ref s)) = hourly_slice {
            if !s.is_full_day && self.traffic_preset_override.is_none() {
                let pct = ((s.total_bytes as f64 / today_full_bytes as f64) * 100.0).round() as u32;
                (
                    format!("{}–{} 区间流量", s.start_hour, s.end_hour),
                    format!("占今日 {pct}%"),
                    format_bytes(s.total_bytes),
                    format!(
                        "{} 个时段 · 代理 {} · 直连 {}",
                        s.hour_count,
                        format_bytes(s.proxied_bytes),
                        format_bytes(s.direct_bytes)
                    ),
                )
            } else if let Some(preset) = self.traffic_preset_override {
                let pair = self.traffic_stat_db.global_pair(preset);
                let month_tot = self
                    .traffic_stat_db
                    .global_pair(TrafficWindow::ThisMonth)
                    .total();
                (
                    format!("{}总流量", preset.title_label()),
                    if month_tot > 0 {
                        format!("本月 {}", format_bytes(month_tot))
                    } else {
                        String::new()
                    },
                    format_bytes(pair.total()),
                    format!(
                        "↓ {} · ↑ {}",
                        format_bytes(pair.down),
                        format_bytes(pair.up)
                    ),
                )
            } else {
                let pair = self.traffic_stat_db.global_pair(TrafficWindow::Today);
                let month_tot = self
                    .traffic_stat_db
                    .global_pair(TrafficWindow::ThisMonth)
                    .total();
                (
                    "今日累计总流量".to_string(),
                    if month_tot > 0 {
                        format!("本月 {}", format_bytes(month_tot))
                    } else {
                        String::new()
                    },
                    format_bytes(pair.total().max(s.total_bytes)),
                    format!(
                        "↓ {} · ↑ {}",
                        format_bytes(pair.down),
                        format_bytes(pair.up)
                    ),
                )
            }
        } else if !self.traffic_stat_db.is_empty() {
            let pair = self.traffic_stat_db.global_pair(app_window);
            (
                format!("{}总流量", app_window.title_label()),
                String::new(),
                format_bytes(pair.total()),
                format!(
                    "↓ {} · ↑ {}",
                    format_bytes(pair.down),
                    format_bytes(pair.up)
                ),
            )
        } else {
            (
                "当前统计总流量".to_string(),
                String::new(),
                format_bytes(scope_total_bytes),
                String::new(),
            )
        };

        // KPI 3: Selected Time-Range Proxy vs Direct Split
        let (split_title, direct_b, proxy_b) = if is_month_mode {
            let (d, pr) = self
                .traffic_stat_db
                .direct_vs_proxy(TrafficWindow::ThisMonth);
            ("本月代理 / 直连分流".to_string(), d, pr)
        } else if let Some((_, ref s)) = hourly_slice {
            if !s.is_full_day && self.traffic_preset_override.is_none() {
                (
                    format!("{}–{} 分流占比", s.start_hour, s.end_hour),
                    s.direct_bytes,
                    s.proxied_bytes,
                )
            } else if let Some(preset) = self.traffic_preset_override {
                let (d, pr) = self.traffic_stat_db.direct_vs_proxy(preset);
                (format!("{}分流占比", preset.title_label()), d, pr)
            } else {
                (
                    "今日代理 / 直连分流".to_string(),
                    s.direct_bytes,
                    s.proxied_bytes,
                )
            }
        } else if !self.traffic_stat_db.is_empty() {
            let (d, pr) = self.traffic_stat_db.direct_vs_proxy(app_window);
            (format!("{}分流占比", app_window.title_label()), d, pr)
        } else if let Some(ref ts) = self.traffic_summary {
            ("本次运行分流".to_string(), ts.direct_bytes, ts.proxy_bytes)
        } else {
            ("代理 / 直连分流".to_string(), 0, 0)
        };

        let split_sum = direct_b.saturating_add(proxy_b);
        let proxy_pct = if split_sum > 0 {
            ((proxy_b as f64 / split_sum as f64) * 100.0).round() as u32
        } else {
            0
        };
        let proxy_bar_frac = if split_sum > 0 {
            (proxy_b as f32 / split_sum as f32).clamp(0.04, 0.96)
        } else {
            0.5
        };

        // KPI 4: Peak Hour (when zoomed on hourly) OR Top App in Window
        let top_app_info = app_rows.first().map(|a| {
            let b = a.down_bytes.saturating_add(a.up_bytes);
            let pct = if scope_total_bytes > 0 {
                ((b as f64 / scope_total_bytes as f64) * 100.0).round() as u32
            } else {
                0
            };
            (display_process_name(&a.process), b, pct)
        });

        let (kpi4_title, kpi4_tag, kpi4_value, kpi4_sub) = if is_historical_slice {
            if let Some((_, ref s)) = hourly_slice {
                if let Some(ref pk) = s.peak_hour {
                    (
                        "区间峰值时段".to_string(),
                        format!("{} 时段", pk.hour),
                        format_bytes(pk.total_bytes),
                        format!(
                            "代理 {} · 直连 {}",
                            format_bytes(pk.proxied_bytes),
                            format_bytes(pk.direct_bytes)
                        ),
                    )
                } else {
                    (
                        "区间峰值时段".to_string(),
                        format!("{} 个时段", s.hour_count),
                        "0 B".to_string(),
                        "选定区间暂无流量".to_string(),
                    )
                }
            } else {
                (
                    "活跃应用概览".to_string(),
                    format!("共 {scope_app_count} 应用"),
                    "0 B".to_string(),
                    String::new(),
                )
            }
        } else if let Some((top_name, top_bytes, top_pct)) = top_app_info {
            (
                format!("{}流量最高", app_window.short_label()),
                format!("共 {scope_app_count} 应用"),
                format_bytes(top_bytes),
                format!("Top 1: {top_name} · 占 {top_pct}%"),
            )
        } else {
            (
                "活跃应用概览".to_string(),
                format!("共 {scope_app_count} 应用"),
                "0 B".to_string(),
                "暂无应用流量记录".to_string(),
            )
        };

        let kpi_strip = h_flex()
            .w_full()
            .items_stretch()
            .gap_3()
            // KPI 1: Live Throughput
            .child(
                card(p)
                    .flex_1()
                    .min_h(px(92.))
                    .p_3p5()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_muted)
                                    .child("实时吞吐速率"),
                            )
                            .child(breathing_dot("kpi-live-dot", px(5.5), p.success)),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .font_family(mono.clone())
                            .text_color(p.fg)
                            .child(format!("↓ {down_rate_str}")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_family(mono.clone())
                            .text_color(p.accent)
                            .child(format!("↑ {up_rate_str}")),
                    ),
            )
            // KPI 2: Time-Range Total Traffic
            .child(
                card(p)
                    .flex_1()
                    .min_h(px(92.))
                    .p_3p5()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_muted)
                                    .truncate()
                                    .child(kpi2_title),
                            )
                            .when(!kpi2_tag.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(px(10.))
                                        .font_family(mono.clone())
                                        .text_color(p.fg_muted)
                                        .flex_shrink_0()
                                        .child(kpi2_tag),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .font_family(mono.clone())
                            .text_color(p.fg)
                            .child(kpi2_total_str),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_family(mono.clone())
                            .text_color(p.fg_muted)
                            .truncate()
                            .child(kpi2_split_str),
                    ),
            )
            // KPI 3: Proxy vs Direct Split
            .child(
                card(p)
                    .flex_1()
                    .min_h(px(92.))
                    .p_3p5()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_muted)
                                    .truncate()
                                    .child(split_title),
                            )
                            .when(split_sum > 0, |el| {
                                el.child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.accent)
                                        .flex_shrink_0()
                                        .child(format!("代理 {proxy_pct}%")),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .h(px(7.))
                            .my_1()
                            .rounded_full()
                            .bg(p.success.opacity(0.75))
                            .overflow_hidden()
                            .child(div().h_full().w(relative(proxy_bar_frac)).bg(p.accent)),
                    )
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(color_dot(p.accent, px(5.)))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_family(mono.clone())
                                            .text_color(p.fg_secondary)
                                            .child(format_bytes(proxy_b)),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(color_dot(p.success, px(5.)))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_family(mono.clone())
                                            .text_color(p.fg_secondary)
                                            .child(format_bytes(direct_b)),
                                    ),
                            ),
                    ),
            )
            // KPI 4: Window Peak or Top App
            .child(
                card(p)
                    .flex_1()
                    .min_h(px(92.))
                    .p_3p5()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg_muted)
                                    .truncate()
                                    .child(kpi4_title),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_family(mono.clone())
                                    .text_color(p.accent)
                                    .flex_shrink_0()
                                    .child(kpi4_tag),
                            ),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .font_family(mono.clone())
                            .text_color(p.fg)
                            .child(kpi4_value),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_family(mono.clone())
                            .text_color(p.fg_muted)
                            .truncate()
                            .child(kpi4_sub),
                    ),
            );

        // ---------------------------------------------------------------------
        // Dual Vector Charts Row: AreaChart + ECharts DataZoom Slider | Policy Donut
        // ---------------------------------------------------------------------
        let has_chart_data = !full_hours.is_empty() || !self.traffic_stat_db.is_empty();
        let charts_row: Option<AnyElement> = if !has_chart_data {
            None
        } else {
            let show_hourly_chart = !is_month_mode && hourly_slice.is_some();
            let last_month_tot = self.traffic_stat_db.global.last_month.total();
            let month_tot_global = self
                .traffic_stat_db
                .global_pair(TrafficWindow::ThisMonth)
                .total();
            let (d_m, pr_m) = self
                .traffic_stat_db
                .direct_vs_proxy(TrafficWindow::ThisMonth);
            let month_tot_display = month_tot_global.max(d_m.saturating_add(pr_m));

            let (trend_points, area_title, area_peak_badge, area_proxy_total, area_direct_total): (
                Vec<TrendPoint>,
                String,
                Option<String>,
                u64,
                u64,
            ) = if show_hourly_chart {
                let (sliced_hrs, s) = hourly_slice.as_ref().unwrap();
                let pts: Vec<TrendPoint> = sliced_hrs
                    .iter()
                    .map(|pt| TrendPoint {
                        label: pt.hour.clone(),
                        tooltip_title: format!(
                            "今日 {} · 合计 {}",
                            pt.hour,
                            format_bytes(pt.total_bytes)
                        ),
                        direct_bytes: pt.direct_bytes,
                        proxied_bytes: pt.proxied_bytes,
                    })
                    .collect();
                let title = if s.is_full_day {
                    "今日分时流量趋势".to_string()
                } else {
                    format!("分时流量趋势 · {}–{}", s.start_hour, s.end_hour)
                };
                let peak_str = s
                    .peak_hour
                    .as_ref()
                    .map(|pk| format!("峰值 {} · {}", pk.hour, format_bytes(pk.total_bytes)));
                (pts, title, peak_str, s.proxied_bytes, s.direct_bytes)
            } else {
                let title = if is_month_mode {
                    "本月 Top 8 应用流量分布".to_string()
                } else {
                    format!("{} Top 8 应用流量分布", app_window.short_label())
                };
                let badge = if is_month_mode {
                    Some(format!("本月合计 {}", format_bytes(month_tot_display)))
                } else {
                    Some(format!("合计 {}", format_bytes(scope_total_bytes)))
                };
                (
                    Vec::new(),
                    title,
                    badge,
                    if is_month_mode { pr_m } else { proxy_b },
                    if is_month_mode { d_m } else { direct_b },
                )
            };

            let max_series_mb = trend_points
                .iter()
                .map(|pt| pt.proxied_bytes.max(pt.direct_bytes))
                .max()
                .unwrap_or(1024 * 1024) as f64
                / (1024.0 * 1024.0);
            let y_max_mb = (max_series_mb * 1.10).max(1.0);
            let area_accent = p.accent;
            let area_success = p.success;
            let area_fill_top_a = if p.is_dark { 0.34 } else { 0.24 };
            let area_fill_top_s = if p.is_dark { 0.28 } else { 0.20 };

            // Quick window preset pills (syncs the ECharts dataZoom slider immediately)
            let preset_pills = h_flex()
                .p(px(2.))
                .gap(px(2.))
                .rounded_lg()
                .bg(p.surface_subtle)
                .border_1()
                .border_color(p.border)
                .flex_shrink_0()
                .children(
                    [
                        (TrafficWindow::M60, "lt-preset-1h", "1h"),
                        (TrafficWindow::H6, "lt-preset-6h", "6h"),
                        (TrafficWindow::H12, "lt-preset-12h", "12h"),
                        (TrafficWindow::Today, "lt-preset-today", "今日"),
                        (TrafficWindow::ThisMonth, "lt-preset-month", "本月"),
                    ]
                    .map(|(preset, id_str, label)| {
                        let is_active = match preset {
                            TrafficWindow::Today => {
                                self.traffic_preset_override.is_none()
                                    && hourly_slice.as_ref().is_none_or(|(_, s)| s.is_full_day)
                            }
                            other => self.traffic_preset_override == Some(other),
                        };
                        div()
                            .id(id_str)
                            .test_support()
                            .px_2()
                            .py(px(2.))
                            .rounded_md()
                            .text_size(px(11.))
                            .cursor_pointer()
                            .when(is_active, |el| {
                                el.bg(p.surface)
                                    .text_color(p.accent)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .shadow_xs()
                            })
                            .when(!is_active, |el| {
                                el.text_color(p.fg_muted).hover(move |s| s.text_color(p.fg))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.apply_traffic_preset(preset, cx);
                            }))
                            .child(label)
                    }),
                );

            // ECharts-style dataZoom Miniature Overview Range Brush (ONLY in Today hourly mode!)
            let data_zoom_slider: Option<AnyElement> = if show_hourly_chart && full_hours.len() >= 2
            {
                let n_hrs = full_hours.len();
                let min_span = 1.0_f32 / (n_hrs - 1) as f32;
                let sel_start = if is_month_mode {
                    0.0_f32
                } else {
                    self.zoom_start.clamp(0.0, 1.0 - min_span)
                };
                let sel_end = if is_month_mode {
                    1.0_f32
                } else {
                    self.zoom_end.clamp(sel_start + min_span, 1.0)
                };
                let sel_width = (sel_end - sel_start).max(min_span);
                let is_zoomed = !is_month_mode && (sel_start > 0.005 || sel_end < 0.995);
                let dragging_move = self
                    .zoom_drag
                    .is_some_and(|d| d.kind == ZoomDragKind::MoveWindow);

                let mini_max_mb = full_hours
                    .iter()
                    .map(|pt| pt.total_bytes)
                    .max()
                    .unwrap_or(1024 * 1024) as f64
                    / (1024.0 * 1024.0);
                let mini_y_max = (mini_max_mb * 1.12).max(1.0);
                let mini_stroke = p.accent.opacity(if p.is_dark { 0.55 } else { 0.48 });
                let mini_fill_top = p.accent.opacity(if p.is_dark { 0.18 } else { 0.13 });
                let dim_mask_bg = if p.is_dark {
                    hsla(0.0, 0.0, 0.0, 0.34)
                } else {
                    hsla(220.0 / 360.0, 0.16, 0.45, 0.06)
                };
                let sel_fill_bg = p.accent.opacity(if p.is_dark { 0.22 } else { 0.14 });
                let sel_top_bar_bg = p.accent.opacity(if p.is_dark { 0.58 } else { 0.38 });
                let handle_border = p.accent.opacity(if p.is_dark { 0.85 } else { 0.72 });

                let first_hr = full_hours
                    .first()
                    .map(|h| h.hour.clone())
                    .unwrap_or_default();
                let last_hr = full_hours
                    .last()
                    .map(|h| h.hour.clone())
                    .unwrap_or_default();
                let range_caption = if is_month_mode {
                    "当前展示本月累计 · 拖动下方滑块切回今日分时区间".to_string()
                } else if let Some((_, ref s)) = hourly_slice {
                    if s.is_full_day {
                        format!(
                            "今日全天 ({} – {}) · 拖动左右手柄缩放，拖动蓝条平移",
                            s.start_hour, s.end_hour
                        )
                    } else {
                        format!(
                            "已选 {} – {} · {} 个时段 · {}",
                            s.start_hour,
                            s.end_hour,
                            s.hour_count,
                            format_bytes(s.total_bytes)
                        )
                    }
                } else {
                    String::new()
                };

                let bounds_cell = self.zoom_bounds.clone();
                let entity_weak = cx.weak_entity();
                let interactive_layer = canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, window, _| {
                        bounds_cell.set(bounds);

                        let e_down = entity_weak.clone();
                        let b_down = bounds;
                        window.on_mouse_event(move |ev: &MouseDownEvent, phase, _, cx| {
                            if !phase.bubble() || ev.button != MouseButton::Left {
                                return;
                            }
                            let in_y = ev.position.y >= b_down.origin.y - px(5.)
                                && ev.position.y <= b_down.bottom() + px(5.);
                            let in_x = ev.position.x >= b_down.origin.x - px(9.)
                                && ev.position.x <= b_down.right() + px(9.);
                            if !in_x || !in_y {
                                return;
                            }
                            let _ = e_down.update(cx, |app, cx| {
                                if ev.click_count >= 2 {
                                    app.reset_traffic_zoom(cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                let w = f32::from(b_down.size.width).max(1.0);
                                let x = f32::from(ev.position.x - b_down.origin.x);
                                let s_px = app.zoom_start * w;
                                let e_px = app.zoom_end * w;
                                let near_l = (x - s_px).abs() <= 12.0;
                                let near_r = (x - e_px).abs() <= 12.0;

                                let kind = if near_l && near_r {
                                    if x <= (s_px + e_px) * 0.5 {
                                        ZoomDragKind::LeftHandle
                                    } else {
                                        ZoomDragKind::RightHandle
                                    }
                                } else if near_l {
                                    ZoomDragKind::LeftHandle
                                } else if near_r {
                                    ZoomDragKind::RightHandle
                                } else if x > s_px && x < e_px {
                                    ZoomDragKind::MoveWindow
                                } else {
                                    // Clicked outside selection: center current span around click
                                    let click_f = (x / w).clamp(0.0, 1.0);
                                    let span = (app.zoom_end - app.zoom_start).clamp(min_span, 1.0);
                                    let ns = (click_f - span * 0.5).clamp(0.0, 1.0 - span);
                                    app.zoom_start = ns;
                                    app.zoom_end = ns + span;
                                    ZoomDragKind::MoveWindow
                                };

                                app.traffic_preset_override = None;
                                app.zoom_drag = Some(ZoomDragState {
                                    kind,
                                    origin_x: ev.position.x,
                                    origin_start: app.zoom_start,
                                    origin_end: app.zoom_end,
                                });
                                cx.stop_propagation();
                                cx.notify();
                            });
                        });

                        let e_move = entity_weak.clone();
                        let b_move = bounds_cell.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                            if !phase.bubble() {
                                return;
                            }
                            let _ = e_move.update(cx, |app, cx| {
                                let Some(drag) = app.zoom_drag else {
                                    return;
                                };
                                if !ev.dragging() {
                                    app.zoom_drag = None;
                                    cx.notify();
                                    return;
                                }
                                let b = b_move.get();
                                let w = f32::from(b.size.width).max(1.0);
                                let dx = f32::from(ev.position.x - drag.origin_x) / w;
                                match drag.kind {
                                    ZoomDragKind::LeftHandle => {
                                        app.zoom_start = (drag.origin_start + dx)
                                            .clamp(0.0, (drag.origin_end - min_span).max(0.0));
                                    }
                                    ZoomDragKind::RightHandle => {
                                        app.zoom_end = (drag.origin_end + dx)
                                            .clamp((drag.origin_start + min_span).min(1.0), 1.0);
                                    }
                                    ZoomDragKind::MoveWindow => {
                                        let span = (drag.origin_end - drag.origin_start)
                                            .clamp(min_span, 1.0);
                                        let ns = (drag.origin_start + dx).clamp(0.0, 1.0 - span);
                                        app.zoom_start = ns;
                                        app.zoom_end = ns + span;
                                    }
                                }
                                app.traffic_preset_override = None;
                                cx.notify();
                            });
                        });

                        let e_up = entity_weak.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if !phase.bubble() {
                                return;
                            }
                            let _ = e_up.update(cx, |app, cx| {
                                if app.zoom_drag.take().is_some() {
                                    cx.notify();
                                }
                            });
                        });
                    },
                )
                .absolute()
                .inset_0();

                Some(
                    v_flex()
                        .w_full()
                        .pl(px(42.))
                        .pr(px(6.))
                        .gap_1()
                        // Outer unclipped wrapper so the left/right vertical handle capsules
                        // cleanly straddle the 0% and 100% borders (just like ECharts dataZoom)
                        .child(
                            div()
                                .id("lt-echarts-datazoom")
                                .test_support()
                                .w_full()
                                .h(px(34.))
                                .relative()
                                // Layer 1: Bordered mini overview track (clipped to rounded corners)
                                .child(
                                    div()
                                        .w_full()
                                        .h_full()
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface_subtle)
                                        .overflow_hidden()
                                        .relative()
                                        // Full-day miniature AreaChart preview
                                        .child(
                                            div().absolute().inset_0().child(
                                                AreaChart::new(full_hours.clone())
                                                    .id("lt-datazoom-mini-area")
                                                    .x(|pt| SharedString::from(pt.hour.clone()))
                                                    .y(|pt| {
                                                        pt.total_bytes as f64 / (1024.0 * 1024.0)
                                                    })
                                                    .stroke(mini_stroke)
                                                    .fill(linear_gradient(
                                                        180.0,
                                                        linear_color_stop(mini_fill_top, 0.0),
                                                        linear_color_stop(
                                                            mini_stroke.opacity(0.01),
                                                            1.0,
                                                        ),
                                                    ))
                                                    .natural()
                                                    .y_domain(0.0, mini_y_max)
                                                    .y_padding(4.0, 0.0)
                                                    .x_axis(false)
                                                    .y_axis(false)
                                                    .grid(false)
                                                    .interactive(false)
                                                    .appear(false),
                                            ),
                                        )
                                        // Left dimmed veil outside selection
                                        .when(sel_start > 0.002, |el| {
                                            el.child(
                                                div()
                                                    .absolute()
                                                    .top_0()
                                                    .bottom_0()
                                                    .left_0()
                                                    .w(relative(sel_start))
                                                    .bg(dim_mask_bg),
                                            )
                                        })
                                        // Right dimmed veil outside selection
                                        .when(sel_end < 0.998, |el| {
                                            el.child(
                                                div()
                                                    .absolute()
                                                    .top_0()
                                                    .bottom_0()
                                                    .left(relative(sel_end))
                                                    .right_0()
                                                    .bg(dim_mask_bg),
                                            )
                                        })
                                        // Selected time window highlight band + top ECharts move grip bar
                                        .child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left(relative(sel_start))
                                                .w(relative(sel_width))
                                                .bg(sel_fill_bg)
                                                .border_l_1()
                                                .border_r_1()
                                                .border_color(p.accent.opacity(0.55))
                                                .cursor(if dragging_move {
                                                    CursorStyle::ClosedHand
                                                } else {
                                                    CursorStyle::OpenHand
                                                })
                                                // Top ECharts move tab (`|||`)
                                                .child(
                                                    h_flex()
                                                        .w_full()
                                                        .h(px(7.))
                                                        .bg(sel_top_bar_bg)
                                                        .items_center()
                                                        .justify_center()
                                                        .gap(px(2.))
                                                        .child(
                                                            div()
                                                                .w(px(1.))
                                                                .h(px(3.5))
                                                                .bg(rgb(0xffffff).opacity(0.88)),
                                                        )
                                                        .child(
                                                            div()
                                                                .w(px(1.))
                                                                .h(px(3.5))
                                                                .bg(rgb(0xffffff).opacity(0.88)),
                                                        )
                                                        .child(
                                                            div()
                                                                .w(px(1.))
                                                                .h(px(3.5))
                                                                .bg(rgb(0xffffff).opacity(0.88)),
                                                        ),
                                                ),
                                        ),
                                )
                                // Layer 2: Interactive bounds & global drag canvas
                                .child(interactive_layer)
                                // Layer 3: Left vertical capsule resize handle (ECharts style)
                                .child(
                                    div()
                                        .absolute()
                                        .top(px(6.))
                                        .left(relative(sel_start))
                                        .ml(px(-5.))
                                        .w(px(10.))
                                        .h(px(22.))
                                        .rounded(px(4.))
                                        .bg(p.surface)
                                        .border_1()
                                        .border_color(handle_border)
                                        .shadow_xs()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor(CursorStyle::ResizeLeftRight)
                                        .child(
                                            div()
                                                .w(px(1.5))
                                                .h(px(9.))
                                                .rounded_full()
                                                .bg(p.accent.opacity(0.55)),
                                        ),
                                )
                                // Layer 4: Right vertical capsule resize handle (ECharts style)
                                .child(
                                    div()
                                        .absolute()
                                        .top(px(6.))
                                        .left(relative(sel_end))
                                        .ml(px(-5.))
                                        .w(px(10.))
                                        .h(px(22.))
                                        .rounded(px(4.))
                                        .bg(p.surface)
                                        .border_1()
                                        .border_color(handle_border)
                                        .shadow_xs()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor(CursorStyle::ResizeLeftRight)
                                        .child(
                                            div()
                                                .w(px(1.5))
                                                .h(px(9.))
                                                .rounded_full()
                                                .bg(p.accent.opacity(0.55)),
                                        ),
                                ),
                        )
                        // Compact timeline scale + selection badge underneath the brush
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .font_family(mono.clone())
                                        .text_color(p.fg_muted)
                                        .flex_shrink_0()
                                        .child(first_hr),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(if is_zoomed {
                                                    p.accent
                                                } else {
                                                    p.fg_muted
                                                })
                                                .font_weight(if is_zoomed {
                                                    FontWeight::MEDIUM
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .truncate()
                                                .child(range_caption),
                                        )
                                        .when(is_zoomed, |el| {
                                            el.child(
                                                div()
                                                    .id("lt-datazoom-reset")
                                                    .test_support()
                                                    .px_1p5()
                                                    .py(px(1.))
                                                    .rounded_md()
                                                    .bg(p.accent_soft)
                                                    .text_size(px(10.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.accent)
                                                    .flex_shrink_0()
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.reset_traffic_zoom(cx);
                                                    }))
                                                    .child("重置全天"),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .font_family(mono.clone())
                                        .text_color(p.fg_muted)
                                        .flex_shrink_0()
                                        .child(last_hr),
                                ),
                        )
                        .into_any_element(),
                )
            } else {
                None
            };

            // Monthly Top-8 Apps Vertical BarChart + Honest Context Footer (when in Monthly mode)
            let monthly_chart_and_footer: Option<(AnyElement, AnyElement)> = if !show_hourly_chart {
                let bar_palette = [
                    p.accent,
                    p.info,
                    p.violet,
                    p.teal,
                    p.success,
                    p.warning,
                    p.accent.opacity(0.75),
                    p.info.opacity(0.75),
                ];
                let denom_tot = scope_total_bytes.max(month_tot_display).max(1) as f64;
                let bar_data: Vec<MonthlyAppBar> = app_rows
                    .iter()
                    .take(8)
                    .enumerate()
                    .map(|(i, row)| {
                        let full = display_process_name(&row.process);
                        let tot = row.down_bytes.saturating_add(row.up_bytes);
                        let pct = (tot as f64 / denom_tot) * 100.0;
                        MonthlyAppBar {
                            short_name: SharedString::from(short_app_bar_label(&full)),
                            full_name: SharedString::from(full),
                            mb: (tot as f64 / (1024.0 * 1024.0)).max(0.1),
                            value_text: SharedString::from(format_bytes(tot)),
                            tooltip_detail: SharedString::from(format!(
                                "{} · ↓{} ↑{} ({:.1}%)",
                                format_bytes(tot),
                                format_bytes(row.down_bytes),
                                format_bytes(row.up_bytes),
                                pct
                            )),
                            color: bar_palette[i % bar_palette.len()],
                        }
                    })
                    .collect();

                let bar_corners = Corners {
                    top_left: px(5.),
                    top_right: px(5.),
                    bottom_left: px(0.),
                    bottom_right: px(0.),
                };

                let chart_el = if bar_data.is_empty() {
                    div()
                        .w_full()
                        .h(px(174.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(p.fg_muted)
                        .child("暂无本月应用流量统计")
                        .into_any_element()
                } else {
                    div()
                        .w_full()
                        .h(px(174.))
                        .child(
                            BarChart::new(bar_data)
                                .id("lt-monthly-top-apps-bar")
                                .alignment(BarAlignment::Bottom)
                                .band(|d| d.short_name.clone())
                                .value(|d| d.mb)
                                .fill_gradient(|d, _, _| {
                                    [
                                        linear_color_stop(d.color, 0.0),
                                        linear_color_stop(d.color.opacity(0.62), 1.0),
                                    ]
                                })
                                .corner_radii(bar_corners)
                                .min_length(4.0)
                                .max_band_width(px(36.))
                                .grid(true)
                                .value_axis(true)
                                .value_tick_count(4)
                                .value_tick_format(|mb| {
                                    let b = (mb.max(0.0) * 1024.0 * 1024.0) as u64;
                                    if b == 0 {
                                        "0".to_string()
                                    } else {
                                        format_bytes(b)
                                    }
                                })
                                .label(|d| d.value_text.clone())
                                .label_color(|d| d.color)
                                .tooltip_title(|d| d.full_name.clone())
                                .tooltip_value(|d, _| d.tooltip_detail.clone())
                                .appear_key(self.telemetry_seq),
                        )
                        .into_any_element()
                };

                let today_share_pct = if month_tot_display > 0 {
                    (today_full_bytes as f64 / month_tot_display as f64) * 100.0
                } else {
                    0.0
                };
                let period_meta = if last_month_tot > 0 {
                    format!(
                        "上月 {} · 今日占本月 {:.1}% · Surge 仅保留今日按小时曲线",
                        format_bytes(last_month_tot),
                        today_share_pct
                    )
                } else {
                    format!(
                        "今日占本月 {:.1}% · Surge 仅保留今日按小时曲线",
                        today_share_pct
                    )
                };

                let footer_el = h_flex()
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .rounded_lg()
                    .bg(p.surface_subtle)
                    .border_1()
                    .border_color(p.border)
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(p.fg_muted)
                            .truncate()
                            .child(period_meta),
                    )
                    .when(!full_hours.is_empty(), |el| {
                        el.child(
                            div()
                                .id("lt-back-to-hourly")
                                .test_support()
                                .px_2()
                                .py(px(2.))
                                .rounded_md()
                                .bg(p.accent_soft)
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.accent)
                                .flex_shrink_0()
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.accent.opacity(0.22)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reset_traffic_zoom(cx);
                                }))
                                .child("切回今日分时滑块"),
                        )
                    })
                    .into_any_element();

                Some((chart_el, footer_el))
            } else {
                None
            };

            let area_card = card(p)
                .flex_1()
                .min_w_0()
                .p_4()
                .flex()
                .flex_col()
                .justify_between()
                .gap_2()
                .child(
                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.fg)
                                        .flex_shrink_0()
                                        .child(area_title),
                                )
                                .child(preset_pills),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_3()
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_1()
                                                .child(color_dot(p.accent, px(6.)))
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(p.fg_secondary)
                                                        .child(format!(
                                                            "代理 {}",
                                                            format_bytes(area_proxy_total)
                                                        )),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_1()
                                                .child(color_dot(p.success, px(6.)))
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(p.fg_secondary)
                                                        .child(format!(
                                                            "直连 {}",
                                                            format_bytes(area_direct_total)
                                                        )),
                                                ),
                                        ),
                                )
                                .when_some(area_peak_badge, |el, badge| {
                                    el.child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_family(mono.clone())
                                            .px_2()
                                            .py(px(1.))
                                            .rounded_full()
                                            .bg(p.accent_soft)
                                            .text_color(p.accent)
                                            .flex_shrink_0()
                                            .child(badge),
                                    )
                                }),
                        ),
                )
                .child(
                    if let Some((bar_el, footer_el)) = monthly_chart_and_footer {
                        v_flex()
                            .w_full()
                            .gap_2()
                            .child(bar_el)
                            .child(footer_el)
                            .into_any_element()
                    } else if trend_points.len() < 2 {
                        div()
                            .w_full()
                            .h(px(154.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child("当前时间范围暂无趋势样本")
                            .into_any_element()
                    } else {
                        let x_ticks = trend_points.len().min(6);
                        div()
                            .w_full()
                            .h(px(154.))
                            .child(
                                AreaChart::new(trend_points)
                                    .id("lt-hourly-area-chart")
                                    .x(|pt| SharedString::from(pt.label.clone()))
                                    .y(|pt| pt.proxied_bytes as f64 / (1024.0 * 1024.0))
                                    .stroke(area_accent)
                                    .fill(linear_gradient(
                                        180.0,
                                        linear_color_stop(
                                            area_accent.opacity(area_fill_top_a),
                                            0.0,
                                        ),
                                        linear_color_stop(area_accent.opacity(0.01), 1.0),
                                    ))
                                    .natural()
                                    .name("代理流量")
                                    .y(|pt| pt.direct_bytes as f64 / (1024.0 * 1024.0))
                                    .stroke(area_success)
                                    .fill(linear_gradient(
                                        180.0,
                                        linear_color_stop(
                                            area_success.opacity(area_fill_top_s),
                                            0.0,
                                        ),
                                        linear_color_stop(area_success.opacity(0.01), 1.0),
                                    ))
                                    .natural()
                                    .name("直连流量")
                                    .y_domain(0.0, y_max_mb)
                                    .y_axis(true)
                                    .y_tick_count(4)
                                    .y_tick_format(|mb| {
                                        let b = (mb.max(0.0) * 1024.0 * 1024.0) as u64;
                                        if b == 0 {
                                            "0".to_string()
                                        } else {
                                            format_bytes(b)
                                        }
                                    })
                                    .x_tick_count(x_ticks)
                                    .grid(true)
                                    .tooltip_title(|pt| {
                                        SharedString::from(pt.tooltip_title.clone())
                                    })
                                    .tooltip_value(|pt, idx, _| {
                                        let b = if idx == 0 {
                                            pt.proxied_bytes
                                        } else {
                                            pt.direct_bytes
                                        };
                                        SharedString::from(format_bytes(b))
                                    })
                                    .appear_key(self.telemetry_seq),
                            )
                            .into_any_element()
                    },
                )
                .children(data_zoom_slider);

            // Donut PieChart synchronized to the active range
            let (
                raw_policies,
                active_nodes,
                donut_title,
                donut_badge,
                donut_center_total,
                donut_center_sub,
            ): (Vec<PolicyTrafficStat>, usize, String, String, u64, String) = if is_historical_slice
            {
                let mut items = Vec::new();
                if proxy_b > 0 {
                    items.push(PolicyTrafficStat {
                        policy: "代理出口".to_string(),
                        bytes: proxy_b,
                    });
                }
                if direct_b > 0 {
                    items.push(PolicyTrafficStat {
                        policy: "DIRECT".to_string(),
                        bytes: direct_b,
                    });
                }
                (
                    items,
                    2,
                    format!("{range_short} 区间分流"),
                    "历史时段直连/代理".to_string(),
                    direct_b.saturating_add(proxy_b),
                    "区间总量".to_string(),
                )
            } else if !self.traffic_stat_db.is_empty() {
                let (pols, cnt) = self.traffic_stat_db.top_policies_grouped(app_window, 5);
                let tot = self
                    .traffic_stat_db
                    .global_pair(app_window)
                    .total()
                    .max(pols.iter().map(|x| x.bytes).sum());
                (
                    pols,
                    cnt,
                    format!("{}出口节点占比", app_window.short_label()),
                    format!("{} 个活跃节点", cnt.max(1)),
                    tot,
                    format!("{}总量", app_window.short_label()),
                )
            } else if let Some(ref ht) = self.hourly_traffic {
                let pols = ht.top_policies_grouped(5);
                let cnt = ht
                    .policies
                    .iter()
                    .filter(|x| x.bytes >= 1024 * 1024)
                    .count();
                (
                    pols,
                    cnt,
                    "今日出口节点占比".to_string(),
                    format!("{} 个主力节点", cnt.max(1)),
                    ht.total_today_bytes(),
                    "今日总量".to_string(),
                )
            } else {
                (
                    Vec::new(),
                    0,
                    "出口节点占比".to_string(),
                    "暂无数据".to_string(),
                    0,
                    "总量".to_string(),
                )
            };

            let _ = active_nodes;
            let policy_sum: u64 = raw_policies.iter().map(|x| x.bytes).sum::<u64>().max(1);
            let fallback_palette = [p.accent, p.violet, p.info, p.warning, p.teal];
            let mut color_idx = 0usize;
            let slices: Vec<DonutSlice> = raw_policies
                .into_iter()
                .map(|pol| {
                    let color = if pol.policy.eq_ignore_ascii_case("DIRECT") {
                        p.success
                    } else if pol.policy == "其他节点" {
                        p.fg_muted.opacity(0.55)
                    } else {
                        let c = fallback_palette[color_idx % fallback_palette.len()];
                        color_idx += 1;
                        c
                    };
                    let pct = (pol.bytes as f64 / policy_sum as f64 * 100.0) as f32;
                    DonutSlice {
                        short_label: SharedString::from(short_policy_label(&pol.policy, 16)),
                        label: SharedString::from(pol.policy),
                        bytes: pol.bytes,
                        mb: (pol.bytes as f64 / (1024.0 * 1024.0)).max(0.05) as f32,
                        pct,
                        color,
                    }
                })
                .collect();

            let legend_rows: Vec<_> = slices
                .iter()
                .map(|s| {
                    let bar_frac = (s.pct / 100.0).clamp(0.03, 1.0);
                    v_flex()
                        .w_full()
                        .gap(px(3.))
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .min_w_0()
                                        .flex_1()
                                        .child(color_dot(s.color, px(6.5)))
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg)
                                                .truncate()
                                                .child(s.short_label.clone()),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .font_family(mono.clone())
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child(format_bytes(s.bytes)),
                                        )
                                        .child(
                                            div()
                                                .w(px(32.))
                                                .text_right()
                                                .text_size(px(10.))
                                                .text_color(p.fg_muted)
                                                .child(format!("{:.0}%", s.pct)),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(3.))
                                .rounded_full()
                                .bg(p.surface_subtle)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(bar_frac))
                                        .rounded_full()
                                        .bg(s.color.opacity(0.85)),
                                ),
                        )
                })
                .collect();

            let donut_card =
                card(p)
                    .w(px(404.))
                    .flex_shrink_0()
                    .p_4()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .truncate()
                                    .child(donut_title),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .px_2()
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_color(p.fg_muted)
                                    .flex_shrink_0()
                                    .child(donut_badge),
                            ),
                    )
                    .child(if slices.is_empty() {
                        div()
                            .w_full()
                            .flex_1()
                            .min_h(px(178.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child("当前时间范围暂无节点统计")
                            .into_any_element()
                    } else {
                        h_flex()
                            .w_full()
                            .flex_1()
                            .min_h(px(178.))
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .w(px(136.))
                                    .h(px(164.))
                                    .flex_shrink_0()
                                    .relative()
                                    .child(
                                        PieChart::new(slices)
                                            .id("lt-policy-donut")
                                            .inner_radius_ratio(0.62)
                                            .outer_radius(58.0)
                                            .pad_angle(0.032)
                                            .value(|s| s.mb)
                                            .color(|s| s.color)
                                            .tooltip_name(|s| s.label.clone())
                                            .tooltip_value(|s, _, pct| {
                                                SharedString::from(format!(
                                                    "{} ({:.1}%)",
                                                    format_bytes(s.bytes),
                                                    pct
                                                ))
                                            })
                                            .appear_key(self.telemetry_seq),
                                    )
                                    // Centered total inside the donut hole
                                    .child(
                                        v_flex()
                                            .absolute()
                                            .top(px(62.))
                                            .left(px(32.))
                                            .w(px(72.))
                                            .h(px(40.))
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .font_family(mono.clone())
                                                    .text_color(p.fg)
                                                    .child(format_bytes(donut_center_total)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(9.5))
                                                    .text_color(p.fg_muted)
                                                    .child(donut_center_sub),
                                            ),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .justify_center()
                                    .children(legend_rows),
                            )
                            .into_any_element()
                    })
                    .when(is_historical_slice, |el| {
                        el.child(div().text_size(px(10.5)).text_color(p.fg_muted).child(
                            "注：Surge 历史单时段仅统计直连 / 代理，拖回最右端可查看各节点明细",
                        ))
                    });

            Some(
                h_flex()
                    .w_full()
                    .items_stretch()
                    .gap_3()
                    .child(area_card)
                    .child(donut_card)
                    .into_any_element(),
            )
        };

        // ---------------------------------------------------------------------
        // Section Header: Synced Window Badge + Auto-Refresh + Expand/Collapse All
        // ---------------------------------------------------------------------
        let all_app_keys: Vec<String> = app_rows.iter().map(|a| a.process.clone()).collect();
        let any_expanded = all_app_keys
            .iter()
            .any(|k| self.expanded_traffic_apps.contains_key(k));

        let scope_summary_pill = if is_historical_slice {
            format!(
                "历史区间 {range_title} 无单时段应用明细 · 当前展示今日累计（{scope_app_count} 个应用）"
            )
        } else {
            format!(
                "{} · 共 {} 个应用 · 合计 {}",
                app_window.title_label(),
                scope_app_count,
                format_bytes(scope_total_bytes)
            )
        };

        let section_bar = h_flex()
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
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .flex_shrink_0()
                            .child("按应用流量排行"),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .px_2()
                            .py(px(1.5))
                            .rounded_full()
                            .bg(if is_historical_slice {
                                p.warning.opacity(if p.is_dark { 0.14 } else { 0.10 })
                            } else {
                                p.surface
                            })
                            .border_1()
                            .border_color(if is_historical_slice {
                                p.warning.opacity(0.35)
                            } else {
                                p.border
                            })
                            .text_color(if is_historical_slice {
                                p.warning
                            } else {
                                p.fg_muted
                            })
                            .truncate()
                            .child(scope_summary_pill),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    // Expand / Collapse All toggle button
                    .when(!app_rows.is_empty(), |el| {
                        let keys_for_toggle = all_app_keys.clone();
                        el.child(
                            h_flex()
                                .id("lt-toggle-expand-all")
                                .test_support()
                                .px_2p5()
                                .py_1()
                                .rounded_lg()
                                .bg(p.surface)
                                .border_1()
                                .border_color(p.border)
                                .items_center()
                                .gap_1p5()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.fg_secondary)
                                .cursor_pointer()
                                .hover(move |s| s.border_color(p.accent).text_color(p.accent))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if any_expanded {
                                        this.expanded_traffic_apps.clear();
                                    } else {
                                        for k in &keys_for_toggle {
                                            if !this.expanded_traffic_apps.contains_key(k) {
                                                this.traffic_expand_seq =
                                                    this.traffic_expand_seq.wrapping_add(1);
                                                this.expanded_traffic_apps
                                                    .insert(k.clone(), this.traffic_expand_seq);
                                            }
                                        }
                                    }
                                    cx.notify();
                                }))
                                .child(spring_disclosure_arrow(
                                    "lt-expand-all-arrow",
                                    any_expanded,
                                    px(12.),
                                    if any_expanded { p.accent } else { p.fg_muted },
                                ))
                                .child(if any_expanded {
                                    "全部收起"
                                } else {
                                    "全部展开"
                                }),
                        )
                    })
                    .child(
                        h_flex()
                            .id("lt-auto-refresh-toggle")
                            .test_support()
                            .px_2p5()
                            .py_1()
                            .rounded_lg()
                            .border_1()
                            .border_color(if self.live_auto_refresh {
                                p.success.opacity(0.40)
                            } else {
                                p.border
                            })
                            .bg(if self.live_auto_refresh {
                                p.success.opacity(if p.is_dark { 0.14 } else { 0.09 })
                            } else {
                                p.surface
                            })
                            .items_center()
                            .gap_1p5()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if self.live_auto_refresh {
                                p.success
                            } else {
                                p.fg_muted
                            })
                            .cursor_pointer()
                            .hover(move |s| s.border_color(p.accent))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_live_auto_refresh(cx);
                            }))
                            .child(color_dot(
                                if self.live_auto_refresh {
                                    p.success
                                } else {
                                    p.fg_muted
                                },
                                px(6.),
                            ))
                            .child(if self.live_auto_refresh {
                                "自动刷新 · 3s"
                            } else {
                                "已暂停刷新"
                            }),
                    ),
            );

        // ---------------------------------------------------------------------
        // Collapsible Per-App Cards (Collapsed by Default + Rotating Arrow Button)
        // ---------------------------------------------------------------------
        let cards: Vec<AnyElement> = if app_rows.is_empty() {
            vec![
                card(p)
                    .p_10()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .w(px(44.))
                            .h(px(44.))
                            .rounded_full()
                            .bg(p.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::Globe)
                                    .size(px(20.))
                                    .text_color(p.accent),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("当前时间范围暂无活跃应用记录"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child("拖动上方时间范围滑块切换更长时段，或点击右上角「刷新请求」"),
                    )
                    .into_any_element(),
            ]
        } else {
            app_rows
                .into_iter()
                .enumerate()
                .map(|(a_idx, app)| {
                    let display_name = display_process_name(&app.process);
                    let rule_proc_val = rule_process_value(&app.process);
                    let app_override = self
                        .workspace
                        .find_active_override(&app.process, RuleType::ProcessName)
                        .or_else(|| {
                            self.workspace
                                .find_active_override(&rule_proc_val, RuleType::ProcessName)
                        })
                        .cloned();
                    let app_icon = self.resolve_app_icon(&app.process);
                    let app_total = app.down_bytes.saturating_add(app.up_bytes);
                    let app_share_pct = if scope_total_bytes > 0 {
                        ((app_total as f64 / scope_total_bytes as f64) * 100.0).round() as u32
                    } else {
                        0
                    };
                    let app_bar_w =
                        ((app_total as f32 / max_app_bytes as f32) * 84.0).clamp(6.0, 84.0);
                    let expand_seq = self.expanded_traffic_apps.get(&app.process).copied();
                    let is_expanded = expand_seq.is_some();

                    let app_group_pills: Vec<_> = quick_groups
                        .iter()
                        .map(|g| {
                            let is_active = app_override.as_ref().is_some_and(|r| r.group == g.id);
                            let proc_name = rule_proc_val.clone();
                            let gid = g.id.clone();
                            let gcol = p.group_color(&g.id);
                            h_flex()
                                .id(SharedString::from(format!("lt-app-{a_idx}-{}", g.id)))
                                .px_2()
                                .py(px(3.))
                                .rounded_md()
                                .border_1()
                                .items_center()
                                .gap_1()
                                .text_size(px(11.))
                                .cursor_pointer()
                                .when(is_active, |el| {
                                    el.bg(gcol)
                                        .border_color(gcol)
                                        .text_color(p.accent_fg)
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .when(!is_active, |el| {
                                    el.bg(p.surface)
                                        .border_color(p.border_strong)
                                        .text_color(p.fg_secondary)
                                        .hover(move |s| {
                                            s.bg(gcol.opacity(0.12))
                                                .text_color(gcol)
                                                .border_color(gcol)
                                        })
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.assign_direct(
                                        proc_name.clone(),
                                        RuleType::ProcessName,
                                        gid.clone(),
                                        "实时流量一键归组".to_string(),
                                        cx,
                                    );
                                }))
                                .when(!is_active, |el| el.child(color_dot(gcol, px(5.))))
                                .child(g.label.clone())
                        })
                        .collect();

                    let host_count = app.hosts.len();
                    let expanded_body: Option<AnyElement> = expand_seq.map(|seq| {
                        let max_host_bytes = app
                            .hosts
                            .iter()
                            .map(|h| h.total_bytes())
                            .max()
                            .unwrap_or(1)
                            .max(1);

                        let body = if app.hosts.is_empty() {
                            div()
                                .w_full()
                                .px_4()
                                .py_3()
                                .border_t_1()
                                .border_color(p.border)
                                .text_xs()
                                .text_color(p.fg_muted)
                                .child("暂无该应用的细分域名记录，可直接使用右侧「整 App」策略按钮分流")
                        } else {
                            let host_rows: Vec<_> = app
                                .hosts
                                .iter()
                                .enumerate()
                                .map(|(h_idx, hs)| {
                                    let host_override = self
                                        .workspace
                                        .find_active_override(&hs.host, RuleType::DomainSuffix)
                                        .cloned();

                                    let host_pills: Vec<_> = quick_groups
                                        .iter()
                                        .map(|g| {
                                            let active = host_override
                                                .as_ref()
                                                .is_some_and(|r| r.group == g.id);
                                            let h_val = hs.host.clone();
                                            let gid = g.id.clone();
                                            let app_n = display_name.clone();
                                            let gcol = p.group_color(&g.id);
                                            div()
                                                .id(SharedString::from(format!(
                                                    "lt-h-{a_idx}-{h_idx}-{}",
                                                    g.id
                                                )))
                                                .px_2()
                                                .py(px(2.))
                                                .rounded_md()
                                                .border_1()
                                                .text_size(px(11.))
                                                .cursor_pointer()
                                                .when(active, |el| {
                                                    el.bg(gcol)
                                                        .border_color(gcol)
                                                        .text_color(p.accent_fg)
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                })
                                                .when(!active, |el| {
                                                    el.bg(p.surface)
                                                        .border_color(p.border)
                                                        .text_color(p.fg_muted)
                                                        .hover(move |s| {
                                                            s.bg(gcol.opacity(0.12))
                                                                .text_color(gcol)
                                                                .border_color(gcol)
                                                        })
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.assign_direct(
                                                        h_val.clone(),
                                                        RuleType::DomainSuffix,
                                                        gid.clone(),
                                                        format!("来自 {app_n}"),
                                                        cx,
                                                    );
                                                }))
                                                .child(g.label.clone())
                                        })
                                        .collect();

                                    let bar_w = ((hs.total_bytes() as f32 / max_host_bytes as f32)
                                        * 48.0)
                                        .clamp(5.0, 48.0);

                                    h_flex()
                                        .w_full()
                                        .flex_shrink_0()
                                        .px_4()
                                        .py_2()
                                        .justify_between()
                                        .items_center()
                                        .gap_3()
                                        .border_t_1()
                                        .border_color(p.border)
                                        .hover(move |s| s.bg(p.surface_hover))
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_2p5()
                                                .min_w_0()
                                                .flex_1()
                                                .child(
                                                    div()
                                                        .w(px(48.))
                                                        .h(px(4.5))
                                                        .rounded_full()
                                                        .bg(p.surface_subtle)
                                                        .flex_shrink_0()
                                                        .overflow_hidden()
                                                        .child(
                                                            div()
                                                                .w(px(bar_w))
                                                                .h_full()
                                                                .rounded_full()
                                                                .bg(p.accent.opacity(0.78)),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(p.fg)
                                                        .truncate()
                                                        .child(hs.host.clone()),
                                                )
                                                .when_some(host_override, |el, r| {
                                                    let gcol = p.group_color(&r.group);
                                                    el.child(policy_badge(r.group, gcol, p))
                                                }),
                                        )
                                        // Auto-fit bytes column (never clips Up/Down)
                                        .child(
                                            h_flex()
                                                .flex_shrink_0()
                                                .justify_end()
                                                .items_center()
                                                .gap_2p5()
                                                .font_family(mono.clone())
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.fg)
                                                        .flex_shrink_0()
                                                        .child(format_bytes(hs.total_bytes())),
                                                )
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .flex_shrink_0()
                                                        .text_size(px(10.5))
                                                        .child(
                                                            div()
                                                                .text_color(p.success)
                                                                .child(format!(
                                                                    "↓{}",
                                                                    format_bytes(hs.down_bytes)
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_color(p.fg_muted)
                                                                .child(format!(
                                                                    "↑{}",
                                                                    format_bytes(hs.up_bytes)
                                                                )),
                                                        ),
                                                )
                                                .when(hs.hits > 0, |el| {
                                                    el.child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(p.fg_muted)
                                                            .flex_shrink_0()
                                                            .child(format!("{}次", hs.hits)),
                                                    )
                                                }),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_1()
                                                .flex_shrink_0()
                                                .children(host_pills),
                                        )
                                })
                                .collect();

                            v_flex()
                                .w_full()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .px_4()
                                        .py_1p5()
                                        .border_t_1()
                                        .border_color(p.border)
                                        .bg(p.surface_subtle.opacity(0.6))
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(p.fg_muted)
                                                .child(format!(
                                                    "{} · 共 {} 个主要域名",
                                                    app.host_period_note, host_count
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(p.fg_muted)
                                                .child("点击右侧策略标签可一键添加域名分流规则"),
                                        ),
                                )
                                .children(host_rows)
                        };

                        animated_panel(
                            SharedString::from(format!("lt-app-body-{}-{seq}", app.process)),
                            body,
                        )
                        .into_any_element()
                    });

                    let monogram = display_name
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_else(|| "A".to_string());
                    let key_for_btn = app.process.clone();
                    let key_for_row = app.process.clone();

                    card(p)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            h_flex()
                                .id(SharedString::from(format!("lt-app-header-{a_idx}")))
                                .w_full()
                                .px_3p5()
                                .py_3()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .bg(if is_expanded {
                                    p.surface_subtle
                                } else {
                                    p.surface
                                })
                                .hover(move |s| s.bg(p.surface_hover))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_traffic_app_expand(key_for_row.clone(), cx);
                                }))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2p5()
                                        .min_w_0()
                                        .flex_1()
                                        // Dedicated Rotating Directional Arrow Button (0° → 90° clockwise spring)
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "lt-app-toggle-{a_idx}"
                                                )))
                                                .test_support()
                                                .w(px(28.))
                                                .h(px(28.))
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(if is_expanded {
                                                    p.accent.opacity(0.45)
                                                } else {
                                                    p.border_strong
                                                })
                                                .bg(if is_expanded {
                                                    p.accent_soft
                                                } else {
                                                    p.surface_subtle
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .flex_shrink_0()
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.border_color(p.accent).bg(p.accent_soft)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_traffic_app_expand(
                                                        key_for_btn.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child(spring_disclosure_arrow(
                                                    SharedString::from(format!(
                                                        "lt-app-arrow-{}",
                                                        app.process
                                                    )),
                                                    is_expanded,
                                                    px(14.),
                                                    if is_expanded {
                                                        p.accent
                                                    } else {
                                                        p.fg_secondary
                                                    },
                                                )),
                                        )
                                        // Real macOS App Icon or Sleek Monogram
                                        .child(if let Some(icon) = app_icon {
                                            img(icon)
                                                .w(px(34.))
                                                .h(px(34.))
                                                .rounded_lg()
                                                .flex_shrink_0()
                                                .into_any_element()
                                        } else {
                                            div()
                                                .w(px(34.))
                                                .h(px(34.))
                                                .rounded_lg()
                                                .bg(p.accent_soft)
                                                .border_1()
                                                .border_color(p.accent.opacity(0.24))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .flex_shrink_0()
                                                .text_sm()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(p.accent)
                                                .child(monogram)
                                                .into_any_element()
                                        })
                                        .child(
                                            v_flex()
                                                .min_w_0()
                                                .gap_1()
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .text_size(px(13.5))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(p.fg)
                                                                .truncate()
                                                                .child(display_name.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.5))
                                                                .font_family(mono.clone())
                                                                .font_weight(FontWeight::BOLD)
                                                                .px_2()
                                                                .py(px(1.5))
                                                                .rounded_full()
                                                                .bg(p.accent_soft)
                                                                .text_color(p.accent)
                                                                .flex_shrink_0()
                                                                .child(format_bytes(app_total)),
                                                        )
                                                        .when_some(app_override, |el, r| {
                                                            let gcol = p.group_color(&r.group);
                                                            el.child(policy_badge(
                                                                format!("整 App · {}", r.group),
                                                                gcol,
                                                                p,
                                                            ))
                                                        }),
                                                )
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .w(px(84.))
                                                                .h(px(4.5))
                                                                .rounded_full()
                                                                .bg(p.surface_subtle)
                                                                .border_1()
                                                                .border_color(p.border)
                                                                .overflow_hidden()
                                                                .flex_shrink_0()
                                                                .child(
                                                                    div()
                                                                        .w(px(app_bar_w))
                                                                        .h_full()
                                                                        .rounded_full()
                                                                        .bg(p.accent),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.))
                                                                .font_family(mono.clone())
                                                                .text_color(p.success)
                                                                .child(format!(
                                                                    "↓ {}",
                                                                    format_bytes(app.down_bytes)
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.))
                                                                .font_family(mono.clone())
                                                                .text_color(p.fg_secondary)
                                                                .child(format!(
                                                                    "↑ {}",
                                                                    format_bytes(app.up_bytes)
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.))
                                                                .text_color(p.fg_muted)
                                                                .child(if app.total_hits > 0 {
                                                                    format!(
                                                                        "{} 次请求 · {} 个域名 · 占 {}%",
                                                                        app.total_hits,
                                                                        host_count,
                                                                        app_share_pct
                                                                    )
                                                                } else if host_count > 0 {
                                                                    format!(
                                                                        "{} 个域名 · 占 {}%",
                                                                        host_count, app_share_pct
                                                                    )
                                                                } else {
                                                                    format!("占 {}%", app_share_pct)
                                                                }),
                                                        ),
                                                ),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.fg_muted)
                                                .pr_0p5()
                                                .child("整 App:"),
                                        )
                                        .children(app_group_pills),
                                ),
                        )
                        .children(expanded_body)
                        .into_any_element()
                })
                .collect()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_5()
                    .pb(px(88.))
                    .gap_4()
                    .child(kpi_strip)
                    .children(charts_row)
                    .child(section_bar)
                    .children(cards),
            )
    }

    // -------------------------------------------------------------------------
    // View 3: Airports & Subscriptions Management
    // -------------------------------------------------------------------------
    pub(super) fn render_subscriptions_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let mono = cx.theme().mono_font_family.clone();

        let airports: Vec<&ExternalResource> = self
            .external_resources
            .iter()
            .filter(|r| r.kind.contains("机场"))
            .collect();
        let rulesets: Vec<&ExternalResource> = self
            .external_resources
            .iter()
            .filter(|r| !r.kind.contains("机场"))
            .collect();

        let render_res_card = |r: &ExternalResource, is_airport: bool| {
            let icon = if is_airport {
                IconName::Globe
            } else {
                IconName::FileText
            };
            let accent = if is_airport { p.accent } else { p.teal };
            card(p)
                .p_4()
                .flex()
                .flex_col()
                .gap_2p5()
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_3()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2p5()
                                .min_w_0()
                                .child(
                                    div()
                                        .w(px(30.))
                                        .h(px(30.))
                                        .rounded_lg()
                                        .bg(accent.opacity(0.12))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .child(Icon::new(icon).size(px(15.)).text_color(accent)),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.fg)
                                        .truncate()
                                        .child(r.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(accent.opacity(0.12))
                                        .text_color(accent)
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex_shrink_0()
                                        .child(r.kind.clone()),
                                )
                                .child(
                                    h_flex()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(p.success.opacity(0.13))
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .child(color_dot(p.success, px(5.)))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.success)
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(r.status.clone()),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.fg_muted)
                                .flex_shrink_0()
                                .child(if r.updated_at.is_empty() {
                                    r.location.clone()
                                } else {
                                    format!("更新于 {}", r.updated_at)
                                }),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .px_3()
                        .py_1p5()
                        .rounded_lg()
                        .bg(p.surface_subtle)
                        .border_1()
                        .border_color(p.border)
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.fg_muted)
                        .truncate()
                        .child(r.url_masked.clone()),
                )
        };

        let airport_cards: Vec<_> = airports
            .into_iter()
            .map(|r| render_res_card(r, true))
            .collect();
        let ruleset_cards: Vec<_> = rulesets
            .into_iter()
            .map(|r| render_res_card(r, false))
            .collect();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_5()
                    .pb(px(88.))
                    .gap_5()
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .gap_2p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .child("机场订阅与节点源"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_color(p.fg_muted)
                                            .child(format!("{}", airport_cards.len())),
                                    ),
                            )
                            .children(airport_cards),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .gap_2p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .child("外部规则集 RULE-SET"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_color(p.fg_muted)
                                            .child(format!("{}", ruleset_cards.len())),
                                    ),
                            )
                            .children(ruleset_cards),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // View 4: Policy Groups & Latency Test
    // -------------------------------------------------------------------------
    pub(super) fn render_groups_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let mono = cx.theme().mono_font_family.clone();

        // Build horizontal BarChart overview cards: Rules per Group + Today's Top Policy Traffic
        let total_enabled_rules = self
            .workspace
            .rules
            .iter()
            .filter(|r| r.enabled)
            .count()
            .max(1);
        let mut rule_bars: Vec<GroupBarDatum> = self
            .workspace
            .groups
            .iter()
            .map(|g| {
                let cnt = self
                    .workspace
                    .rules
                    .iter()
                    .filter(|r| r.enabled && r.group == g.id)
                    .count();
                GroupBarDatum {
                    label: SharedString::from(short_policy_label(&g.label, 10)),
                    full_name: SharedString::from(g.label.clone()),
                    value: cnt as f64,
                    value_text: SharedString::from(format!("{cnt} 条")),
                    pct: cnt as f64 / total_enabled_rules as f64 * 100.0,
                    color: p.group_color(&g.id),
                }
            })
            .filter(|d| d.value > 0.0)
            .collect();
        rule_bars.sort_by(|a, b| {
            b.value
                .partial_cmp(&a.value)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        rule_bars.truncate(6);

        let policy_bars: Vec<GroupBarDatum> = self
            .hourly_traffic
            .as_ref()
            .map(|ht| {
                let top = ht.top_policies_grouped(5);
                let total = top.iter().map(|x| x.bytes).sum::<u64>().max(1);
                let palette = [p.accent, p.violet, p.info, p.warning, p.teal];
                let mut cidx = 0usize;
                top.into_iter()
                    .map(|pol| {
                        let color = if pol.policy.eq_ignore_ascii_case("DIRECT") {
                            p.success
                        } else if pol.policy == "其他节点" {
                            p.fg_muted
                        } else {
                            let c = palette[cidx % palette.len()];
                            cidx += 1;
                            c
                        };
                        GroupBarDatum {
                            label: SharedString::from(short_policy_label(&pol.policy, 12)),
                            full_name: SharedString::from(pol.policy),
                            value: (pol.bytes as f64 / (1024.0 * 1024.0)).max(0.1),
                            value_text: SharedString::from(format_bytes(pol.bytes)),
                            pct: pol.bytes as f64 / total as f64 * 100.0,
                            color,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        let bar_corners = Corners {
            top_left: px(0.),
            bottom_left: px(0.),
            top_right: px(5.),
            bottom_right: px(5.),
        };

        let overview_charts: Option<AnyElement> = if !rule_bars.is_empty()
            || !policy_bars.is_empty()
        {
            Some(
                h_flex()
                    .w_full()
                    .items_stretch()
                    .gap_3()
                    .when(!rule_bars.is_empty(), |el| {
                        let chart_h = px((rule_bars.len() as f32 * 28.0 + 18.0).max(120.0));
                        el.child(
                            card(p)
                                .flex_1()
                                .min_w_0()
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_2p5()
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child("策略组规则分布"),
                                        )
                                        .child(
                                            div().text_size(px(11.)).text_color(p.fg_muted).child(
                                                format!("共 {} 条启用规则", total_enabled_rules),
                                            ),
                                        ),
                                )
                                .child(
                                    div().w_full().h(chart_h).child(
                                        BarChart::new(rule_bars)
                                            .id("grp-rules-bar")
                                            .alignment(BarAlignment::Left)
                                            .band(|d| d.label.clone())
                                            .value(|d| d.value)
                                            .fill_gradient(|d, _, _| {
                                                [
                                                    linear_color_stop(d.color.opacity(0.62), 0.0),
                                                    linear_color_stop(d.color, 1.0),
                                                ]
                                            })
                                            .corner_radii(bar_corners)
                                            .min_length(4.0)
                                            .max_band_width(px(18.))
                                            .grid(false)
                                            .value_axis(false)
                                            .label(|d| d.value_text.clone())
                                            .label_color(|d| d.color)
                                            .tooltip_title(|d| d.full_name.clone())
                                            .tooltip_value(|d, _| {
                                                SharedString::from(format!(
                                                    "{} ({:.1}%)",
                                                    d.value_text, d.pct
                                                ))
                                            })
                                            .appear_key(self.view_transition_seq),
                                    ),
                                ),
                        )
                    })
                    .when(!policy_bars.is_empty(), |el| {
                        let chart_h = px((policy_bars.len() as f32 * 28.0 + 18.0).max(120.0));
                        el.child(
                            card(p)
                                .flex_1()
                                .min_w_0()
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_2p5()
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child("今日主力出口流量 Top"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .font_family(mono.clone())
                                                .text_color(p.fg_muted)
                                                .child(
                                                    self.hourly_traffic
                                                        .as_ref()
                                                        .map(|h| {
                                                            format!(
                                                                "合计 {}",
                                                                format_bytes(h.total_today_bytes())
                                                            )
                                                        })
                                                        .unwrap_or_default(),
                                                ),
                                        ),
                                )
                                .child(
                                    div().w_full().h(chart_h).child(
                                        BarChart::new(policy_bars)
                                            .id("grp-traffic-bar")
                                            .alignment(BarAlignment::Left)
                                            .band(|d| d.label.clone())
                                            .value(|d| d.value)
                                            .fill_gradient(|d, _, _| {
                                                [
                                                    linear_color_stop(d.color.opacity(0.62), 0.0),
                                                    linear_color_stop(d.color, 1.0),
                                                ]
                                            })
                                            .corner_radii(bar_corners)
                                            .min_length(4.0)
                                            .max_band_width(px(18.))
                                            .grid(false)
                                            .value_axis(false)
                                            .label(|d| d.value_text.clone())
                                            .label_color(|d| d.color)
                                            .tooltip_title(|d| d.full_name.clone())
                                            .tooltip_value(|d, _| {
                                                SharedString::from(format!(
                                                    "{} ({:.1}%)",
                                                    d.value_text, d.pct
                                                ))
                                            })
                                            .appear_key(self.telemetry_seq),
                                    ),
                                ),
                        )
                    })
                    .into_any_element(),
            )
        } else {
            None
        };

        let cards: Vec<_> = self
            .workspace
            .groups
            .iter()
            .enumerate()
            .map(|(idx, g)| {
                let rule_count = self
                    .workspace
                    .rules
                    .iter()
                    .filter(|r| r.enabled && r.group == g.id)
                    .count();
                let is_expanded = self.expanded_group_nodes.as_deref() == Some(g.id.as_str());
                let is_testing = self.testing_group_id.as_deref() == Some(g.id.as_str());
                let latency_info = self.group_latency_results.get(&g.id).cloned();
                let is_builtin = g.id == "DIRECT" || g.id == "REJECT";
                let gcol = p.group_color(&g.id);
                let today_bytes = self.hourly_traffic.as_ref().and_then(|ht| {
                    ht.policies
                        .iter()
                        .find(|pol| {
                            pol.policy.eq_ignore_ascii_case(&g.id)
                                || (!g.selected_node.is_empty()
                                    && pol.policy.eq_ignore_ascii_case(&g.selected_node))
                        })
                        .map(|pol| pol.bytes)
                });

                let gid_filter = g.id.clone();
                let gid_expand = g.id.clone();
                let gid_test = g.id.clone();

                let node_pills: Vec<_> = if is_expanded {
                    g.options
                        .iter()
                        .take(36)
                        .map(|opt| {
                            let is_sel = *opt == g.selected_node;
                            h_flex()
                                .px_2p5()
                                .py_1()
                                .rounded_lg()
                                .border_1()
                                .items_center()
                                .gap_1()
                                .border_color(if is_sel { p.success } else { p.border })
                                .bg(if is_sel {
                                    p.success.opacity(0.13)
                                } else {
                                    p.surface_subtle
                                })
                                .text_xs()
                                .font_weight(if is_sel {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if is_sel { p.success } else { p.fg_secondary })
                                .when(is_sel, |el| el.child(color_dot(p.success, px(5.))))
                                .child(opt.clone())
                        })
                        .collect()
                } else {
                    Vec::new()
                };

                card(p)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_3()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_3()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .w(px(34.))
                                            .h(px(34.))
                                            .rounded_xl()
                                            .bg(gcol.opacity(0.13))
                                            .border_1()
                                            .border_color(gcol.opacity(0.24))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_shrink_0()
                                            .child(color_dot(gcol, px(10.))),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .min_w_0()
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(p.fg)
                                                            .child(g.label.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .px_2()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .bg(p.surface_subtle)
                                                            .border_1()
                                                            .border_color(p.border)
                                                            .text_color(p.fg_muted)
                                                            .child(g.kind.clone()),
                                                    )
                                                    .when_some(today_bytes, |el, tb| {
                                                        el.child(
                                                            div()
                                                                .text_size(px(11.))
                                                                .font_family(mono.clone())
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .px_2()
                                                                .py_0p5()
                                                                .rounded_full()
                                                                .bg(gcol.opacity(0.11))
                                                                .text_color(gcol)
                                                                .child(format!(
                                                                    "今日 {}",
                                                                    format_bytes(tb)
                                                                )),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(color_dot(p.success, px(6.)))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(p.fg_secondary)
                                                            .truncate()
                                                            .child(g.subtitle()),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .when(!is_builtin && self.surge_cli_ready, |el| {
                                        el.child(
                                            h_flex()
                                                .id(SharedString::from(format!("grp-test-{idx}")))
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(p.border_strong)
                                                .bg(p.surface)
                                                .items_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg)
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(p.surface_hover).border_color(p.accent)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.run_group_latency_test(
                                                        gid_test.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .when(is_testing, |el| {
                                                    el.child(spinning_icon(
                                                        SharedString::from(format!(
                                                            "grp-spin-{idx}"
                                                        )),
                                                        px(12.),
                                                        p.accent,
                                                    ))
                                                })
                                                .when(!is_testing, |el| {
                                                    el.child(
                                                        Icon::new(IconName::RefreshCw)
                                                            .size(px(12.))
                                                            .text_color(p.accent),
                                                    )
                                                })
                                                .child(if is_testing {
                                                    "测速中…"
                                                } else {
                                                    "延迟测速"
                                                }),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("grp-view-rules-{idx}")))
                                            .px_2p5()
                                            .py_1p5()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(gcol.opacity(0.28))
                                            .bg(gcol.opacity(0.09))
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(gcol)
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.bg(gcol.opacity(0.16)).border_color(gcol)
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.filter_group_id = Some(gid_filter.clone());
                                                this.switch_view(ActiveView::Routes, cx);
                                            }))
                                            .child(format!("查看 {rule_count} 条规则")),
                                    )
                                    .when(!g.options.is_empty(), |el| {
                                        el.child(
                                            h_flex()
                                                .id(SharedString::from(format!("grp-nodes-{idx}")))
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(p.border_strong)
                                                .bg(p.surface)
                                                .items_center()
                                                .gap_1()
                                                .text_xs()
                                                .text_color(p.fg_secondary)
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(p.surface_hover).text_color(p.fg)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.expanded_group_nodes = if this
                                                        .expanded_group_nodes
                                                        .as_deref()
                                                        == Some(gid_expand.as_str())
                                                    {
                                                        None
                                                    } else {
                                                        this.group_expand_seq =
                                                            this.group_expand_seq.wrapping_add(1);
                                                        Some(gid_expand.clone())
                                                    };
                                                    cx.notify();
                                                }))
                                                .child(format!("{} 节点", g.options.len()))
                                                .child(spring_chevron(
                                                    SharedString::from(format!("chev-node-{idx}")),
                                                    is_expanded,
                                                    px(12.),
                                                    p.fg_muted,
                                                )),
                                        )
                                    }),
                            ),
                    )
                    .when_some(latency_info, |el, info| {
                        let is_err = info.starts_with("测速失败");
                        let col = if is_err { p.danger } else { p.success };
                        el.child(animated_panel(
                            SharedString::from(format!("grp-lat-{idx}")),
                            h_flex()
                                .w_full()
                                .px_3()
                                .py_2()
                                .rounded_lg()
                                .bg(col.opacity(0.11))
                                .border_1()
                                .border_color(col.opacity(0.22))
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Icon::new(if is_err {
                                        IconName::CircleAlert
                                    } else {
                                        IconName::CircleCheck
                                    })
                                    .size(px(13.))
                                    .text_color(col),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(col)
                                        .child(info),
                                ),
                        ))
                    })
                    .when(is_expanded, |el| {
                        el.child(animated_panel(
                            SharedString::from(format!(
                                "grp-drawer-{idx}-{}",
                                self.group_expand_seq
                            )),
                            v_flex()
                                .pt_3()
                                .gap_2()
                                .border_t_1()
                                .border_color(p.border)
                                .child(h_flex().flex_wrap().gap_1p5().children(node_pills)),
                        ))
                    })
            })
            .collect();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_5()
                    .pb(px(88.))
                    .gap_3()
                    .children(overview_charts)
                    .children(cards),
            )
    }

    // -------------------------------------------------------------------------
    // View 5: Dedicated Route Diagnostics (Full Ruleset + Subrule Pipeline!)
    // -------------------------------------------------------------------------
    pub(super) fn render_diagnostics_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let is_diag_busy = self.diag_loading_query.is_some();

        let quick_domains = [
            "baidu.com",
            "github.com",
            "claude.ai",
            "chatgpt.com",
            "youtube.com",
            "huggingface.co",
        ];

        let quick_chips: Vec<_> = quick_domains
            .into_iter()
            .map(|d| {
                div()
                    .id(SharedString::from(format!("diag-q-{d}")))
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface_subtle)
                    .text_xs()
                    .text_color(p.fg_secondary)
                    .cursor_pointer()
                    .hover(move |s| {
                        s.bg(p.accent_soft)
                            .text_color(p.accent)
                            .border_color(p.accent.opacity(0.5))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.diag_input.update(cx, |inp, cx| {
                            inp.set_value(d.to_string(), window, cx);
                        });
                        this.run_diagnostics_for(d, cx);
                    }))
                    .child(d)
            })
            .collect();

        let history_cards: Vec<AnyElement> = if self.diag_history.is_empty() {
            vec![
                card(p)
                    .p_10()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .w(px(46.))
                            .h(px(46.))
                            .rounded_full()
                            .bg(p.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::Inspector)
                                    .size(px(20.))
                                    .text_color(p.accent),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("输入任意域名或点击上方示例开始路由诊断"),
                    )
                    .child(div().text_xs().text_color(p.fg_muted).child(
                        "异步调用 Surge 引擎，完整展示：命中规则/规则集名（如 ChinaMax.list）、子规则、策略组与最终落地节点",
                    ))
                    .into_any_element(),
            ]
        } else {
            self.diag_history
                .iter()
                .enumerate()
                .map(|(idx, exp)| {
                    let pg_col = p.group_color(&exp.policy_group);
                    let rule_col = if exp.is_ruleset_match() {
                        p.success
                    } else if exp.is_final_fallback() {
                        p.warning
                    } else {
                        p.accent
                    };
                    animated_panel(
                        SharedString::from(format!("diag-card-{idx}-{}", exp.query)),
                        card(p)
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(p.fg)
                                                    .child(exp.query.clone()),
                                            )
                                            .when(exp.is_ruleset_match(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_full()
                                                        .bg(p.success.opacity(0.13))
                                                        .text_color(p.success)
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .child("外部规则集命中"),
                                                )
                                            })
                                            .when(exp.is_final_fallback(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_full()
                                                        .bg(p.warning.opacity(0.14))
                                                        .text_color(p.warning)
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .child("默认兜底 FINAL"),
                                                )
                                            }),
                                    )
                                    .child(div().text_xs().text_color(p.fg_muted).child(format!(
                                        "{} · 耗时 {}",
                                        exp.rule_source, exp.duration
                                    ))),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .p_3()
                                    .rounded_xl()
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .items_center()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_lg()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg)
                                            .child(exp.query.clone()),
                                    )
                                    .child(
                                        Icon::new(IconName::ArrowRight)
                                            .size(px(12.))
                                            .text_color(p.fg_muted),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_lg()
                                            .bg(rule_col.opacity(0.12))
                                            .border_1()
                                            .border_color(rule_col.opacity(0.28))
                                            .text_color(rule_col)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(exp.display_rule()),
                                    )
                                    .when(!exp.matched_subrule.is_empty(), |el| {
                                        el.child(
                                            Icon::new(IconName::ArrowRight)
                                                .size(px(12.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .px_2p5()
                                                .py_1()
                                                .rounded_lg()
                                                .bg(p.teal.opacity(0.12))
                                                .border_1()
                                                .border_color(p.teal.opacity(0.25))
                                                .text_color(p.teal)
                                                .child(exp.matched_subrule.clone()),
                                        )
                                    })
                                    .when(!exp.policy_group.is_empty(), |el| {
                                        el.child(
                                            Icon::new(IconName::ArrowRight)
                                                .size(px(12.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(
                                            h_flex()
                                                .px_2p5()
                                                .py_1()
                                                .rounded_lg()
                                                .bg(pg_col.opacity(0.14))
                                                .items_center()
                                                .gap_1p5()
                                                .child(color_dot(pg_col, px(6.)))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(pg_col)
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .child(exp.policy_group.clone()),
                                                ),
                                        )
                                    })
                                    .when(!exp.final_node.is_empty(), |el| {
                                        el.child(
                                            Icon::new(IconName::ArrowRight)
                                                .size(px(12.))
                                                .text_color(p.fg_muted),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .px_2p5()
                                                .py_1()
                                                .rounded_lg()
                                                .bg(p.surface)
                                                .border_1()
                                                .border_color(p.border_strong)
                                                .text_color(p.fg)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(exp.final_node.clone()),
                                        )
                                    }),
                            ),
                    )
                    .into_any_element()
                })
                .collect()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_5()
                    .pb(px(88.))
                    .gap_4()
                    .child(
                        card(p)
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_2p5()
                                    .items_center()
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .h(px(38.))
                                            .items_center()
                                            .gap_1()
                                            .pl_3()
                                            .pr_2()
                                            .rounded_xl()
                                            .border_1()
                                            .border_color(p.border_strong)
                                            .bg(p.surface_subtle)
                                            .child(
                                                Icon::new(IconName::Inspector)
                                                    .size(px(15.))
                                                    .text_color(p.accent),
                                            )
                                            .child(div().flex_1().child(
                                                Input::new(&self.diag_input).appearance(false),
                                            )),
                                    )
                                    .child(
                                        h_flex()
                                            .id("btn-run-diag")
                                            .h(px(38.))
                                            .px_4()
                                            .rounded_xl()
                                            .bg(p.primary_bg())
                                            .text_color(p.accent_fg)
                                            .items_center()
                                            .gap_1p5()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .shadow(p.accent_shadows())
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(p.primary_bg_hover()))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.run_diagnostics_from_input(cx);
                                            }))
                                            .when(is_diag_busy, |el| {
                                                el.child(spinning_icon(
                                                    "diag-btn-spin",
                                                    px(13.),
                                                    p.accent_fg,
                                                ))
                                            })
                                            .when(!is_diag_busy, |el| {
                                                el.child(
                                                    Icon::new(IconName::Search)
                                                        .size(px(13.))
                                                        .text_color(p.accent_fg),
                                                )
                                            })
                                            .child(if is_diag_busy {
                                                "诊断中…"
                                            } else {
                                                "立即诊断"
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg_muted)
                                            .child("快速诊断"),
                                    )
                                    .children(quick_chips),
                            ),
                    )
                    .children(history_cards),
            )
    }

    // -------------------------------------------------------------------------
    // View 6: Pending Draft Diff, Session Changes & Backup Center
    // -------------------------------------------------------------------------
    pub(super) fn render_changes_and_backups_view(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let mono = cx.theme().mono_font_family.clone();

        let pending = self.pending_changes();
        let changes = self.workspace.compute_changes();

        let render_change_rows =
            |items: &[ChangeItem], empty_msg: &'static str| -> Vec<AnyElement> {
                if items.is_empty() {
                    vec![
                        div()
                            .p_6()
                            .text_center()
                            .text_xs()
                            .text_color(p.fg_muted)
                            .child(empty_msg)
                            .into_any_element(),
                    ]
                } else {
                    items
                        .iter()
                        .map(|c| {
                            let (tag, color, desc) = match c {
                                ChangeItem::Added { value, group } => {
                                    ("新增 +", p.success, format!("{value} → {group}"))
                                }
                                ChangeItem::Modified { value, from, to } => {
                                    ("改组 ~", p.warning, format!("{value}: {from} → {to}"))
                                }
                                ChangeItem::Removed { value, group } => {
                                    ("移除 -", p.danger, format!("{value} (原属 {group})"))
                                }
                                ChangeItem::Toggled { value, enabled } => (
                                    if *enabled { "启用" } else { "暂停" },
                                    p.accent,
                                    value.clone(),
                                ),
                                ChangeItem::Updated { value, detail } => {
                                    ("改参 *", p.violet, format!("{value}: {detail}"))
                                }
                            };
                            h_flex()
                                .w_full()
                                .flex_shrink_0()
                                .px_4()
                                .py_2p5()
                                .items_center()
                                .gap_3()
                                .border_t_1()
                                .border_color(p.border)
                                .hover(move |s| s.bg(p.surface_hover))
                                .child(
                                    div()
                                        .text_xs()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .bg(color.opacity(0.14))
                                        .text_color(color)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(tag),
                                )
                                .child(div().text_xs().text_color(p.fg).child(desc))
                                .into_any_element()
                        })
                        .collect()
                }
            };

        let pending_rows = render_change_rows(
            &pending,
            "当前没有待发布的草稿变更，工作区与 Surge 已同步。",
        );
        let change_rows =
            render_change_rows(&changes, "本次会话暂无规则变更，配置与启动时保持一致。");

        let backup_rows: Vec<_> = self
            .backups
            .iter()
            .map(|b| {
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_4()
                    .py_3()
                    .justify_between()
                    .items_center()
                    .border_t_1()
                    .border_color(p.border)
                    .hover(move |s| s.bg(p.surface_hover))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .min_w_0()
                            .child(
                                div()
                                    .w(px(28.))
                                    .h(px(28.))
                                    .rounded_lg()
                                    .bg(p.surface_subtle)
                                    .border_1()
                                    .border_color(p.border)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(
                                        Icon::new(IconName::GalleryVerticalEnd)
                                            .size(px(13.))
                                            .text_color(p.accent),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.fg)
                                            .truncate()
                                            .child(b.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .truncate()
                                            .child(b.path.display().to_string()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .px_2p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(p.surface_subtle)
                            .border_1()
                            .border_color(p.border)
                            .text_color(p.fg_muted)
                            .flex_shrink_0()
                            .child(format!("{} 个文件", b.file_count)),
                    )
            })
            .collect();

        let has_pending = !pending.is_empty();
        let is_draft_only = self.workspace.is_draft_mode;

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_5()
                    .pb(px(96.))
                    .gap_4()
                    // Pending Staged Diff Card
                    .child(
                        card(p)
                            .when(has_pending, |el| el.border_color(p.warning.opacity(0.42)))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                h_flex()
                                    .px_4()
                                    .py_3()
                                    .justify_between()
                                    .items_center()
                                    .bg(if has_pending {
                                        p.warning.opacity(if p.is_dark { 0.12 } else { 0.08 })
                                    } else {
                                        p.surface_subtle
                                    })
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(color_dot(
                                                if has_pending { p.warning } else { p.success },
                                                px(7.),
                                            ))
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child(if is_draft_only {
                                                        "待保存草稿变更"
                                                    } else {
                                                        "待发布变更（尚未写入 Surge）"
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(p.surface)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .text_color(if has_pending {
                                                        p.warning
                                                    } else {
                                                        p.fg_muted
                                                    })
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(format!("{} 处", pending.len())),
                                            ),
                                    )
                                    .when(has_pending && !self.busy, |el| {
                                        el.child(
                                            h_flex()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .id("chg-discard-all")
                                                        .test_support()
                                                        .px_2p5()
                                                        .py_1()
                                                        .rounded_lg()
                                                        .border_1()
                                                        .border_color(p.border_strong)
                                                        .bg(p.surface)
                                                        .text_xs()
                                                        .text_color(p.fg_secondary)
                                                        .cursor_pointer()
                                                        .hover(move |s| {
                                                            s.bg(p.danger.opacity(0.10))
                                                                .text_color(p.danger)
                                                                .border_color(p.danger.opacity(0.4))
                                                        })
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.discard_staged_changes(
                                                                    window, cx,
                                                                );
                                                            },
                                                        ))
                                                        .child("全部放弃"),
                                                )
                                                .child(
                                                    div()
                                                        .id("chg-publish-all")
                                                        .test_support()
                                                        .px_3()
                                                        .py_1()
                                                        .rounded_lg()
                                                        .bg(p.primary_bg())
                                                        .text_color(p.accent_fg)
                                                        .shadow(p.accent_shadows())
                                                        .text_xs()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(p.primary_bg_hover()))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.publish_staged_changes(cx);
                                                        }))
                                                        .child(if is_draft_only {
                                                            "保存草稿 ⌘S"
                                                        } else {
                                                            "发布全部变更 ⌘S"
                                                        }),
                                                ),
                                        )
                                    }),
                            )
                            .children(pending_rows),
                    )
                    .child(
                        card(p)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                h_flex()
                                    .px_4()
                                    .py_3()
                                    .justify_between()
                                    .items_center()
                                    .bg(p.surface_subtle)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child("本次会话累计变更"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(p.surface)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .text_color(p.fg_muted)
                                                    .child(format!("{} 处变更", changes.len())),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id("toggle-src-code")
                                                    .px_2p5()
                                                    .py_1()
                                                    .rounded_lg()
                                                    .border_1()
                                                    .border_color(p.border_strong)
                                                    .bg(p.surface)
                                                    .text_xs()
                                                    .text_color(p.fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.bg(p.surface_hover).border_color(p.accent)
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.show_source_code =
                                                            !this.show_source_code;
                                                        cx.notify();
                                                    }))
                                                    .child(if self.show_source_code {
                                                        "收起规则预览"
                                                    } else {
                                                        "展开规则预览"
                                                    }),
                                            )
                                            .child(
                                                h_flex()
                                                    .id("copy-rules-btn")
                                                    .px_2p5()
                                                    .py_1()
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
                                                        this.copy_rules(cx);
                                                    }))
                                                    .child(
                                                        Icon::new(IconName::Copy)
                                                            .size(px(12.))
                                                            .text_color(p.fg_muted),
                                                    )
                                                    .child("复制完整 [Rule]"),
                                            ),
                                    ),
                            )
                            .children(change_rows)
                            .when(self.show_source_code, |el| {
                                el.child(animated_panel(
                                    "changes-src-preview",
                                    div()
                                        .w_full()
                                        .p_4()
                                        .border_t_1()
                                        .border_color(p.border)
                                        .bg(p.canvas)
                                        .font_family(mono.clone())
                                        .text_xs()
                                        .line_height(relative(1.6))
                                        .text_color(p.fg_secondary)
                                        .child(self.workspace.render_rules(true)),
                                ))
                            }),
                    )
                    .child(
                        card(p)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                h_flex()
                                    .px_4()
                                    .py_3()
                                    .justify_between()
                                    .items_center()
                                    .bg(p.surface_subtle)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.fg)
                                                    .child("配置快照备份"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(p.surface)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .text_color(p.fg_muted)
                                                    .child(format!("{} 份", self.backups.len())),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.fg_muted)
                                            .child("每次发布前自动备份完整 Profiles，随时可还原"),
                                    ),
                            )
                            .children(backup_rows),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // View 7: Final Config (expanded includes + merged local module rules)
    // -------------------------------------------------------------------------
    pub(super) fn render_final_config_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_mode(self.is_dark);
        let mono = cx.theme().mono_font_family.clone();

        let config = self.workspace.render_final_config(!self.show_private_links);
        let line_count = config.lines().count();
        let section_count = config
            .lines()
            .filter(|l| l.starts_with('[') && l.ends_with(']'))
            .count();

        let header = h_flex()
            .px_4()
            .py_3()
            .justify_between()
            .items_center()
            .gap_3()
            .bg(p.surface_subtle)
            .child(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("完整生效配置"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .text_color(p.fg_muted)
                            .child(format!("{line_count} 行")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .text_color(p.fg_muted)
                            .child(format!("{section_count} 个段")),
                    )
                    .when(self.workspace.is_draft_mode, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(p.warning.opacity(0.14))
                                .text_color(p.warning)
                                .child("草稿状态 · 含未应用修改"),
                        )
                    })
                    .when(self.show_private_links, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(p.warning.opacity(0.14))
                                .text_color(p.warning)
                                .child("含私有链接与节点凭据，请勿分享"),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .id("toggle-private-links")
                            .px_2p5()
                            .py_1p5()
                            .rounded_lg()
                            .border_1()
                            .border_color(p.border_strong)
                            .bg(p.surface)
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .text_color(p.fg)
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_hover).border_color(p.accent))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_private_links = !this.show_private_links;
                                cx.notify();
                            }))
                            .child(
                                Icon::new(if self.show_private_links {
                                    IconName::EyeOff
                                } else {
                                    IconName::Eye
                                })
                                .size(px(12.))
                                .text_color(p.fg_muted),
                            )
                            .child(if self.show_private_links {
                                "隐藏私有链接"
                            } else {
                                "显示私有链接"
                            }),
                    )
                    .child(
                        h_flex()
                            .id("copy-final-config")
                            .px_3()
                            .py_1p5()
                            .rounded_lg()
                            .bg(p.primary_bg())
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.accent_fg)
                            .shadow(p.accent_shadows())
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.primary_bg_hover()))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_final_config(cx)))
                            .child(
                                Icon::new(IconName::Copy)
                                    .size(px(12.))
                                    .text_color(p.accent_fg),
                            )
                            .child("复制完整配置"),
                    ),
            );

        let body: AnyElement = if config.is_empty() {
            card(p)
                .p_8()
                .text_center()
                .text_sm()
                .text_color(p.fg_muted)
                .child(
                    self.workspace
                        .error
                        .clone()
                        .unwrap_or_else(|| "当前没有可展示的最终配置".to_string()),
                )
                .into_any_element()
        } else {
            let rows: Vec<AnyElement> = config
                .lines()
                .enumerate()
                .map(|(idx, line)| {
                    let is_section = line.starts_with('[') && line.ends_with(']');
                    let is_comment = line.trim_start().starts_with('#');
                    let color = if is_section {
                        p.accent
                    } else if is_comment {
                        p.fg_muted
                    } else {
                        p.fg
                    };
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .w(px(34.))
                                .flex_shrink_0()
                                .text_right()
                                .text_color(p.fg_muted.opacity(0.5))
                                .child(format!("{}", idx + 1)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .text_color(color)
                                .when(is_section, |el| el.font_weight(FontWeight::BOLD))
                                .child(line.to_string()),
                        )
                        .into_any_element()
                })
                .collect();

            card(p)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(header)
                .child(
                    v_flex()
                        .w_full()
                        .p_4()
                        .gap_0p5()
                        .bg(p.canvas)
                        .border_t_1()
                        .border_color(p.border)
                        .font_family(mono)
                        .text_xs()
                        .line_height(relative(1.7))
                        .children(rows),
                )
                .into_any_element()
        };

        div()
            .id("final-config-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_5()
                    .pb(px(88.))
                    .child(body),
            )
    }
}
