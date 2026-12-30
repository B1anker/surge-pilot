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

mod capture;
mod diagnostics;
mod groups;
mod traffic;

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

