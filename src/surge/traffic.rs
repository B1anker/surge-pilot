use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostTrafficStat {
    pub host: String,
    pub hits: usize,
    pub up_bytes: u64,
    pub down_bytes: u64,
}

impl HostTrafficStat {
    pub fn total_bytes(&self) -> u64 {
        self.up_bytes.saturating_add(self.down_bytes)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppTrafficGroup {
    pub process: String,
    pub total_hits: usize,
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub hosts: Vec<HostTrafficStat>,
}

impl AppTrafficGroup {
    pub fn total_bytes(&self) -> u64 {
        self.up_bytes.saturating_add(self.down_bytes)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrafficSummary {
    pub started_at: String,
    pub down_rate_bps: u64,
    pub up_rate_bps: u64,
    pub total_down_bytes: u64,
    pub total_up_bytes: u64,
    pub direct_bytes: u64,
    pub proxy_bytes: u64,
}

#[allow(dead_code)]
impl TrafficSummary {
    pub fn total_bytes(&self) -> u64 {
        self.total_down_bytes.saturating_add(self.total_up_bytes)
    }
}

/// Parses human-readable byte sizes such as `306 B`, `15 KB`, `513.6 MB`, `6.61 GB`, `50 KB/s`.
pub fn parse_byte_size(raw: &str) -> u64 {
    let cleaned = raw.trim().trim_end_matches("/s").trim();
    let mut parts = cleaned.split_whitespace();
    let Some(num_str) = parts.next() else {
        return 0;
    };
    let Ok(val) = num_str.parse::<f64>() else {
        return 0;
    };
    let unit = parts.next().unwrap_or("B").to_ascii_uppercase();
    let mult = match unit.as_str() {
        "B" => 1.0,
        "KB" | "KIB" => 1024.0,
        "MB" | "MIB" => 1024.0 * 1024.0,
        "GB" | "GIB" => 1024.0 * 1024.0 * 1024.0,
        "TB" | "TIB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (val * mult).max(0.0).round() as u64
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        if b >= 100.0 * MB {
            format!("{:.0} MB", b / MB)
        } else {
            format!("{:.1} MB", b / MB)
        }
    } else if b >= KB {
        if b >= 100.0 * KB {
            format!("{:.0} KB", b / KB)
        } else {
            format!("{:.1} KB", b / KB)
        }
    } else {
        format!("{bytes} B")
    }
}

pub fn format_rate(bps: u64) -> String {
    format!("{}/s", format_bytes(bps))
}

fn parse_up_down_bytes(line: &str) -> (u64, u64) {
    let Some(start) = line.rfind("(Up:") else {
        return (0, 0);
    };
    let tail = &line[start + 1..];
    let inner = tail.split(')').next().unwrap_or(tail);
    let mut up = 0u64;
    let mut down = 0u64;
    for part in inner.split(',') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("Up:") {
            up = parse_byte_size(rest);
        } else if let Some(rest) = p.strip_prefix("Down:") {
            down = parse_byte_size(rest);
        }
    }
    (up, down)
}

fn parse_recent_traffic(stdout: &str) -> Vec<AppTrafficGroup> {
    let mut by_app: HashMap<String, HashMap<String, (usize, u64, u64)>> = HashMap::new();

    for line in stdout.lines() {
        let Some(lt) = line.find('<') else { continue };
        let Some(gt_rel) = line[lt + 1..].find('>') else {
            continue;
        };
        let process = line[lt + 1..lt + 1 + gt_rel].trim().to_string();
        if process.is_empty() {
            continue;
        }
        let (up, down) = parse_up_down_bytes(line);
        let after = line[lt + 1 + gt_rel + 1..].trim();
        let before_stats = after
            .rsplit_once("(Up:")
            .map(|(l, _)| l.trim())
            .unwrap_or(after);
        let mut tokens = before_stats.split_whitespace();
        let _method = tokens.next();
        let Some(raw_target) = tokens.next() else {
            continue;
        };
        let mut host = extract_host(raw_target);
        // Handle IP + (hostname) format like `14.17.79.82:443 (msg-frontier.feishu.cn)`
        if host.is_empty() {
            if let Some(next_tok) = tokens.next() {
                let inner = next_tok.trim_matches(|c| c == '(' || c == ')');
                host = extract_host(inner);
            }
        }
        if host.is_empty() || host.starts_with('[') {
            continue;
        }
        let entry = by_app
            .entry(process)
            .or_default()
            .entry(host)
            .or_insert((0, 0, 0));
        entry.0 += 1;
        entry.1 = entry.1.saturating_add(up);
        entry.2 = entry.2.saturating_add(down);
    }

    let mut groups: Vec<AppTrafficGroup> = by_app
        .into_iter()
        .map(|(process, host_map)| {
            let mut total_hits = 0usize;
            let mut total_up = 0u64;
            let mut total_down = 0u64;
            let mut hosts: Vec<HostTrafficStat> = host_map
                .into_iter()
                .map(|(host, (hits, up_bytes, down_bytes))| {
                    total_hits += hits;
                    total_up = total_up.saturating_add(up_bytes);
                    total_down = total_down.saturating_add(down_bytes);
                    HostTrafficStat {
                        host,
                        hits,
                        up_bytes,
                        down_bytes,
                    }
                })
                .collect();
            hosts.sort_by(|a, b| {
                b.total_bytes()
                    .cmp(&a.total_bytes())
                    .then_with(|| b.hits.cmp(&a.hits))
                    .then_with(|| a.host.cmp(&b.host))
            });
            hosts.truncate(8);
            AppTrafficGroup {
                process,
                total_hits,
                up_bytes: total_up,
                down_bytes: total_down,
                hosts,
            }
        })
        .collect();

    groups.sort_by(|a, b| {
        b.total_bytes()
            .cmp(&a.total_bytes())
            .then_with(|| b.total_hits.cmp(&a.total_hits))
            .then_with(|| a.process.cmp(&b.process))
    });
    groups.truncate(18);
    groups
}

fn parse_in_out_stats(rest: &str) -> (u64, u64, u64, u64) {
    // Format: `In 6.61 GB (50 KB/s), Out 1.95 GB (15 KB/s)`
    let mut in_bytes = 0u64;
    let mut in_rate = 0u64;
    let mut out_bytes = 0u64;
    let mut out_rate = 0u64;
    for part in rest.split(',') {
        let p = part.trim();
        if let Some(val) = p.strip_prefix("In ") {
            let (sz, rt) = val.split_once('(').unwrap_or((val, ""));
            in_bytes = parse_byte_size(sz);
            in_rate = parse_byte_size(rt.trim_end_matches(')'));
        } else if let Some(val) = p.strip_prefix("Out ") {
            let (sz, rt) = val.split_once('(').unwrap_or((val, ""));
            out_bytes = parse_byte_size(sz);
            out_rate = parse_byte_size(rt.trim_end_matches(')'));
        }
    }
    (in_bytes, in_rate, out_bytes, out_rate)
}

fn parse_traffic_summary(stdout: &str) -> TrafficSummary {
    let mut summary = TrafficSummary::default();
    let mut section = "";
    for raw in stdout.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(ts) = trimmed.strip_prefix("Started:") {
            summary.started_at = ts.trim().to_string();
            continue;
        }
        if trimmed == "Interfaces:" {
            section = "interfaces";
            continue;
        }
        if trimmed == "Policies:" {
            section = "policies";
            continue;
        }
        let Some((name, rest)) = trimmed.split_once(':') else {
            continue;
        };
        let name = name.trim();
        let (in_b, in_r, out_b, out_r) = parse_in_out_stats(rest);
        match section {
            "interfaces" => {
                if name != "lo0" {
                    summary.total_down_bytes = summary.total_down_bytes.saturating_add(in_b);
                    summary.total_up_bytes = summary.total_up_bytes.saturating_add(out_b);
                    summary.down_rate_bps = summary.down_rate_bps.saturating_add(in_r);
                    summary.up_rate_bps = summary.up_rate_bps.saturating_add(out_r);
                }
            }
            "policies" => {
                let sum = in_b.saturating_add(out_b);
                if name.eq_ignore_ascii_case("DIRECT") {
                    summary.direct_bytes = summary.direct_bytes.saturating_add(sum);
                } else if !name.eq_ignore_ascii_case("REJECT") {
                    summary.proxy_bytes = summary.proxy_bytes.saturating_add(sum);
                }
            }
            _ => {}
        }
    }
    summary
}

#[derive(Clone, Debug, Default)]
pub struct RecentTrafficSnapshot {
    pub groups: Vec<AppTrafficGroup>,
    pub request_count: usize,
    pub oldest_time: String,
    pub newest_time: String,
}

impl RecentTrafficSnapshot {
    pub fn time_span_label(&self) -> String {
        if self.oldest_time.is_empty() && self.newest_time.is_empty() {
            String::new()
        } else if self.oldest_time == self.newest_time || self.oldest_time.is_empty() {
            self.newest_time.clone()
        } else if self.newest_time.is_empty() {
            self.oldest_time.clone()
        } else {
            format!("{}–{}", self.oldest_time, self.newest_time)
        }
    }
}

fn extract_recent_hhmm(line: &str) -> Option<String> {
    let lb = line.find('[')?;
    let rb = line[lb + 1..].find(']')?;
    let ts = line[lb + 1..lb + 1 + rb].trim();
    // Format: `2026/12/18 18:44`
    ts.split_whitespace().last().map(str::to_string)
}

pub fn parse_recent_traffic_snapshot(stdout: &str) -> RecentTrafficSnapshot {
    let mut request_count = 0usize;
    let mut newest_time = String::new();
    let mut oldest_time = String::new();

    for line in stdout.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with('#') {
            continue;
        }
        request_count += 1;
        if let Some(hhmm) = extract_recent_hhmm(trimmed) {
            if newest_time.is_empty() {
                newest_time = hhmm.clone();
            }
            oldest_time = hhmm;
        }
    }

    RecentTrafficSnapshot {
        groups: parse_recent_traffic(stdout),
        request_count,
        oldest_time,
        newest_time,
    }
}

#[allow(dead_code)]
pub fn fetch_live_traffic() -> Vec<AppTrafficGroup> {
    fetch_live_traffic_snapshot().groups
}

pub fn fetch_live_traffic_snapshot() -> RecentTrafficSnapshot {
    if mihomo::is_mihomo_backend() {
        return mihomo::fetch_live_traffic_snapshot();
    }
    if !has_surge_cli() {
        return RecentTrafficSnapshot::default();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["dump", "recent"])
        .output()
    else {
        return RecentTrafficSnapshot::default();
    };
    if !output.status.success() {
        return RecentTrafficSnapshot::default();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_recent_traffic_snapshot(&stdout)
}

pub fn fetch_traffic_summary() -> Option<TrafficSummary> {
    if mihomo::is_mihomo_backend() {
        return mihomo::fetch_traffic_summary();
    }
    if !has_surge_cli() {
        return None;
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["dump", "traffic"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Some(parse_traffic_summary(&stdout))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HourlyTrafficPoint {
    pub hour: String,
    pub total_bytes: u64,
    pub direct_bytes: u64,
    pub proxied_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyTrafficStat {
    pub policy: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HourlyTrafficReport {
    pub hours: Vec<HourlyTrafficPoint>,
    pub policies: Vec<PolicyTrafficStat>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HourlySliceSummary {
    pub start_idx: usize,
    pub end_idx: usize,
    pub is_full_day: bool,
    pub ends_at_latest: bool,
    pub start_hour: String,
    pub end_hour: String,
    pub hour_count: usize,
    pub total_bytes: u64,
    pub direct_bytes: u64,
    pub proxied_bytes: u64,
    pub peak_hour: Option<HourlyTrafficPoint>,
    pub matched_window: Option<TrafficWindow>,
}

impl HourlyTrafficReport {
    pub fn slice_by_fraction(
        &self,
        start_frac: f32,
        end_frac: f32,
    ) -> Option<(Vec<HourlyTrafficPoint>, HourlySliceSummary)> {
        let n = self.hours.len();
        if n == 0 {
            return None;
        }
        let (start_idx, end_idx) = if n == 1 {
            (0, 0)
        } else {
            let denom = (n - 1) as f32;
            let lo = start_frac.min(end_frac).clamp(0.0, 1.0);
            let hi = start_frac.max(end_frac).clamp(0.0, 1.0);
            let mut s = (lo * denom).round() as usize;
            let mut e = (hi * denom).round() as usize;
            s = s.min(n - 1);
            e = e.min(n - 1);
            if s >= e {
                if e + 1 < n {
                    e = s + 1;
                } else {
                    s = e.saturating_sub(1);
                }
            }
            (s, e)
        };

        let points = self.hours[start_idx..=end_idx].to_vec();
        let is_full_day = start_idx == 0 && end_idx + 1 == n;
        let ends_at_latest = end_idx + 1 == n;
        let hour_count = end_idx - start_idx + 1;
        let total_bytes: u64 = points.iter().map(|p| p.total_bytes).sum();
        let direct_bytes: u64 = points.iter().map(|p| p.direct_bytes).sum();
        let proxied_bytes: u64 = points.iter().map(|p| p.proxied_bytes).sum();
        let peak_hour = points.iter().max_by_key(|p| p.total_bytes).cloned();
        let matched_window = if is_full_day {
            Some(TrafficWindow::Today)
        } else if ends_at_latest {
            if hour_count <= 2 {
                Some(TrafficWindow::M60)
            } else if hour_count <= 8 {
                Some(TrafficWindow::H6)
            } else if hour_count <= 14 {
                Some(TrafficWindow::H12)
            } else {
                Some(TrafficWindow::Today)
            }
        } else {
            None
        };

        let summary = HourlySliceSummary {
            start_idx,
            end_idx,
            is_full_day,
            ends_at_latest,
            start_hour: points.first().map(|p| p.hour.clone()).unwrap_or_default(),
            end_hour: points.last().map(|p| p.hour.clone()).unwrap_or_default(),
            hour_count,
            total_bytes,
            direct_bytes,
            proxied_bytes,
            peak_hour,
            matched_window,
        };
        Some((points, summary))
    }

    pub fn total_today_bytes(&self) -> u64 {
        let by_hour: u64 = self.hours.iter().map(|h| h.total_bytes).sum();
        if by_hour > 0 {
            by_hour
        } else {
            self.policies.iter().map(|p| p.bytes).sum()
        }
    }

    pub fn total_direct_bytes(&self) -> u64 {
        self.hours.iter().map(|h| h.direct_bytes).sum()
    }

    pub fn total_proxied_bytes(&self) -> u64 {
        self.hours.iter().map(|h| h.proxied_bytes).sum()
    }

    #[allow(dead_code)]
    pub fn peak_hour(&self) -> Option<&HourlyTrafficPoint> {
        self.hours.iter().max_by_key(|h| h.total_bytes)
    }

    pub fn top_policies_grouped(&self, max_slices: usize) -> Vec<PolicyTrafficStat> {
        let mut sorted: Vec<PolicyTrafficStat> = self
            .policies
            .iter()
            .filter(|p| p.bytes > 0)
            .cloned()
            .collect();
        sorted.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.policy.cmp(&b.policy)));
        if max_slices == 0 {
            return Vec::new();
        }
        if sorted.len() <= max_slices {
            return sorted;
        }
        let keep = max_slices.saturating_sub(1);
        let other_bytes: u64 = sorted[keep..].iter().map(|p| p.bytes).sum();
        sorted.truncate(keep);
        if other_bytes > 0 {
            sorted.push(PolicyTrafficStat {
                policy: "其他节点".to_string(),
                bytes: other_bytes,
            });
        }
        sorted
    }
}

pub fn parse_hourly_traffic(stdout: &str) -> HourlyTrafficReport {
    let mut report = HourlyTrafficReport::default();
    let mut section = "";
    for raw in stdout.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("Today by hour") {
            section = "hour";
            continue;
        }
        if trimmed.starts_with("Today by policy") {
            section = "policy";
            continue;
        }
        match section {
            "hour" => {
                // Format: `00:00  Total 201.6 MB, DIRECT 5.4 MB, Proxied 196.3 MB`
                let Some((hour, rest)) = trimmed.split_once(char::is_whitespace) else {
                    continue;
                };
                if !hour.contains(':') {
                    continue;
                }
                let mut total_bytes = 0u64;
                let mut direct_bytes = 0u64;
                let mut proxied_bytes = 0u64;
                for part in rest.split(',') {
                    let p = part.trim();
                    if let Some(val) = p.strip_prefix("Total ") {
                        total_bytes = parse_byte_size(val);
                    } else if let Some(val) = p.strip_prefix("DIRECT ") {
                        direct_bytes = parse_byte_size(val);
                    } else if let Some(val) = p.strip_prefix("Proxied ") {
                        proxied_bytes = parse_byte_size(val);
                    }
                }
                report.hours.push(HourlyTrafficPoint {
                    hour: hour.trim().to_string(),
                    total_bytes,
                    direct_bytes,
                    proxied_bytes,
                });
            }
            "policy" => {
                // Format: `🇭🇰 香港 01丨1x HK: 2.16 GB`
                let Some((policy, size_str)) = trimmed.rsplit_once(':') else {
                    continue;
                };
                let policy = policy.trim();
                let bytes = parse_byte_size(size_str);
                if !policy.is_empty() && bytes > 0 {
                    report.policies.push(PolicyTrafficStat {
                        policy: policy.to_string(),
                        bytes,
                    });
                }
            }
            _ => {}
        }
    }
    report
}

pub fn fetch_hourly_traffic() -> Option<HourlyTrafficReport> {
    if mihomo::is_mihomo_backend() {
        return mihomo::fetch_hourly_traffic();
    }
    if !has_surge_cli() {
        return None;
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["dump", "traffic-stat-hourly"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let report = parse_hourly_traffic(&stdout);
    if report.hours.is_empty() && report.policies.is_empty() {
        None
    } else {
        Some(report)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrafficWindow {
    M5 = 0,
    M15 = 1,
    M60 = 2,
    H6 = 3,
    H12 = 4,
    H24 = 5,
    Today = 6,
    ThisMonth = 7,
}

#[allow(dead_code)]
impl TrafficWindow {
    pub const ALL: [TrafficWindow; 8] = [
        TrafficWindow::M5,
        TrafficWindow::M15,
        TrafficWindow::M60,
        TrafficWindow::H6,
        TrafficWindow::H12,
        TrafficWindow::H24,
        TrafficWindow::Today,
        TrafficWindow::ThisMonth,
    ];

    pub fn from_index(idx: usize) -> Self {
        Self::ALL[idx.min(Self::ALL.len() - 1)]
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn short_label(self) -> &'static str {
        match self {
            TrafficWindow::M5 => "5分钟",
            TrafficWindow::M15 => "15分钟",
            TrafficWindow::M60 => "1小时",
            TrafficWindow::H6 => "6小时",
            TrafficWindow::H12 => "12小时",
            TrafficWindow::H24 => "24小时",
            TrafficWindow::Today => "今日",
            TrafficWindow::ThisMonth => "本月",
        }
    }

    pub fn title_label(self) -> &'static str {
        match self {
            TrafficWindow::M5 => "近 5 分钟",
            TrafficWindow::M15 => "近 15 分钟",
            TrafficWindow::M60 => "近 1 小时",
            TrafficWindow::H6 => "近 6 小时",
            TrafficWindow::H12 => "近 12 小时",
            TrafficWindow::H24 => "近 24 小时",
            TrafficWindow::Today => "今日累计",
            TrafficWindow::ThisMonth => "本月累计",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowPair {
    pub down: u64,
    pub up: u64,
}

impl WindowPair {
    pub fn total(self) -> u64 {
        self.down.saturating_add(self.up)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowCounters {
    pub buckets: [WindowPair; 8],
    pub last_month: WindowPair,
    pub total_down: u64,
    pub total_up: u64,
}

impl WindowCounters {
    pub fn get(&self, w: TrafficWindow) -> WindowPair {
        self.buckets[w.index()]
    }

    fn add_field(&mut self, is_in: bool, key: &str, bytes: u64) {
        let slot = match key {
            "m5" => Some(0),
            "m15" => Some(1),
            "m60" => Some(2),
            "h6" => Some(3),
            "h12" => Some(4),
            "h24" => Some(5),
            "today" => Some(6),
            "thisMonth" => Some(7),
            "lastMonth" => {
                if is_in {
                    self.last_month.down = self.last_month.down.saturating_add(bytes);
                } else {
                    self.last_month.up = self.last_month.up.saturating_add(bytes);
                }
                return;
            }
            "total" => {
                if is_in {
                    self.total_down = self.total_down.saturating_add(bytes);
                } else {
                    self.total_up = self.total_up.saturating_add(bytes);
                }
                return;
            }
            _ => None,
        };
        if let Some(i) = slot {
            if is_in {
                self.buckets[i].down = self.buckets[i].down.saturating_add(bytes);
            } else {
                self.buckets[i].up = self.buckets[i].up.saturating_add(bytes);
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TrafficStatDb {
    pub global: WindowCounters,
    pub policies: Vec<(String, WindowCounters)>,
    pub processes: Vec<(String, WindowCounters)>,
}

impl TrafficStatDb {
    pub fn is_empty(&self) -> bool {
        self.global.total_down == 0
            && self.global.total_up == 0
            && self.policies.is_empty()
            && self.processes.is_empty()
    }

    pub fn global_pair(&self, w: TrafficWindow) -> WindowPair {
        self.global.get(w)
    }

    pub fn direct_vs_proxy(&self, w: TrafficWindow) -> (u64, u64) {
        let mut direct = 0u64;
        let mut proxy = 0u64;
        for (name, c) in &self.policies {
            let sum = c.get(w).total();
            if sum == 0 {
                continue;
            }
            if name.eq_ignore_ascii_case("DIRECT") {
                direct = direct.saturating_add(sum);
            } else if !name.eq_ignore_ascii_case("REJECT") {
                proxy = proxy.saturating_add(sum);
            }
        }
        (direct, proxy)
    }

    pub fn top_policies_grouped(
        &self,
        w: TrafficWindow,
        max_slices: usize,
    ) -> (Vec<PolicyTrafficStat>, usize) {
        let mut items: Vec<PolicyTrafficStat> = self
            .policies
            .iter()
            .filter_map(|(name, c)| {
                let bytes = c.get(w).total();
                if bytes > 0 {
                    Some(PolicyTrafficStat {
                        policy: name.clone(),
                        bytes,
                    })
                } else {
                    None
                }
            })
            .collect();
        items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.policy.cmp(&b.policy)));
        let active_count = items
            .iter()
            .filter(|p| p.bytes >= 4096)
            .count()
            .max(items.len().min(1));
        if max_slices == 0 {
            return (Vec::new(), active_count);
        }
        if items.len() <= max_slices {
            return (items, active_count);
        }
        let keep = max_slices.saturating_sub(1);
        let other_bytes: u64 = items[keep..].iter().map(|p| p.bytes).sum();
        items.truncate(keep);
        if other_bytes > 0 {
            items.push(PolicyTrafficStat {
                policy: "其他节点".to_string(),
                bytes: other_bytes,
            });
        }
        (items, active_count)
    }

    pub fn top_processes(
        &self,
        w: TrafficWindow,
        limit: usize,
    ) -> (Vec<(String, WindowPair)>, usize, u64) {
        let mut items: Vec<(String, WindowPair)> = self
            .processes
            .iter()
            .filter_map(|(name, c)| {
                let pair = c.get(w);
                if pair.total() > 0 {
                    Some((name.clone(), pair))
                } else {
                    None
                }
            })
            .collect();
        items.sort_by(|a, b| b.1.total().cmp(&a.1.total()).then_with(|| a.0.cmp(&b.0)));
        let app_count = items.len();
        let total_bytes: u64 = items.iter().map(|(_, p)| p.total()).sum();
        items.truncate(limit);
        (items, app_count, total_bytes)
    }
}

pub fn parse_traffic_stat_db(stdout: &str) -> TrafficStatDb {
    enum Target {
        None,
        Global(bool),
        Policy(String, bool),
        Process(String, bool),
    }

    let mut global = WindowCounters::default();
    let mut policies_map: HashMap<String, WindowCounters> = HashMap::new();
    let mut processes_map: HashMap<String, WindowCounters> = HashMap::new();
    let mut cur = Target::None;

    for raw in stdout.lines() {
        if raw.trim().is_empty() {
            continue;
        }
        if !raw.starts_with(' ') {
            let header = raw.trim();
            if header == "GLOBAL::IN:" {
                cur = Target::Global(true);
            } else if header == "GLOBAL::OUT:" {
                cur = Target::Global(false);
            } else if let Some(rest) = header.strip_prefix("PROCESS::") {
                if let Some(name) = rest.strip_suffix("::IN:") {
                    cur = Target::Process(name.trim().to_string(), true);
                } else if let Some(name) = rest.strip_suffix("::OUT:") {
                    cur = Target::Process(name.trim().to_string(), false);
                } else {
                    cur = Target::None;
                }
            } else if let Some((left, right)) = header.split_once(" [POLICY-NAME::") {
                if right.ends_with("::IN]:") {
                    cur = Target::Policy(left.trim().to_string(), true);
                } else if right.ends_with("::OUT]:") {
                    cur = Target::Policy(left.trim().to_string(), false);
                } else {
                    cur = Target::None;
                }
            } else {
                cur = Target::None;
            }
            continue;
        }

        let Some((key, val)) = raw.trim().split_once(':') else {
            continue;
        };
        let bytes = parse_byte_size(val);
        let key = key.trim();
        match &cur {
            Target::None => {}
            Target::Global(is_in) => global.add_field(*is_in, key, bytes),
            Target::Policy(name, is_in) => {
                policies_map
                    .entry(name.clone())
                    .or_default()
                    .add_field(*is_in, key, bytes);
            }
            Target::Process(name, is_in) => {
                processes_map
                    .entry(name.clone())
                    .or_default()
                    .add_field(*is_in, key, bytes);
            }
        }
    }

    TrafficStatDb {
        global,
        policies: policies_map.into_iter().collect(),
        processes: processes_map.into_iter().collect(),
    }
}

pub fn fetch_traffic_stat_db() -> TrafficStatDb {
    if mihomo::is_mihomo_backend() {
        return mihomo::fetch_traffic_stat_db();
    }
    if !has_surge_cli() {
        return TrafficStatDb::default();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["dump", "traffic-stat"])
        .output()
    else {
        return TrafficStatDb::default();
    };
    if !output.status.success() {
        return TrafficStatDb::default();
    }
    parse_traffic_stat_db(&String::from_utf8_lossy(&output.stdout))
}

pub type TrafficDashboardBundle = (
    RecentTrafficSnapshot,
    Option<TrafficSummary>,
    TrafficStatDb,
    ProcessTrafficBreakdown,
    Option<HourlyTrafficReport>,
    Vec<RuleUsageStat>,
);

/// Starts continuous background traffic sampling when on the mihomo backend.
pub fn ensure_traffic_recorder() {
    mihomo::ensure_traffic_recorder();
}

/// Fetches all live-traffic dashboard sections (one backend poll on mihomo).
pub fn fetch_traffic_dashboard(include_usage: bool) -> TrafficDashboardBundle {
    if mihomo::is_mihomo_backend() {
        return mihomo::fetch_traffic_dashboard(include_usage);
    }
    (
        fetch_live_traffic_snapshot(),
        fetch_traffic_summary(),
        fetch_traffic_stat_db(),
        fetch_process_host_breakdown(),
        fetch_hourly_traffic(),
        if include_usage {
            fetch_rule_usage()
        } else {
            Vec::new()
        },
    )
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalTrafficPeriods {
    pub m5_down: u64,
    pub m5_up: u64,
    pub m60_down: u64,
    pub m60_up: u64,
    pub h24_down: u64,
    pub h24_up: u64,
    pub today_down: u64,
    pub today_up: u64,
    pub month_down: u64,
    pub month_up: u64,
    pub total_down: u64,
    pub total_up: u64,
}

#[allow(dead_code)]
impl GlobalTrafficPeriods {
    pub fn m5_total(&self) -> u64 {
        self.m5_down.saturating_add(self.m5_up)
    }

    pub fn m60_total(&self) -> u64 {
        self.m60_down.saturating_add(self.m60_up)
    }

    pub fn today_total(&self) -> u64 {
        self.today_down.saturating_add(self.today_up)
    }

    pub fn month_total(&self) -> u64 {
        self.month_down.saturating_add(self.month_up)
    }
}

#[allow(dead_code)]
pub fn parse_global_traffic_periods(stdout: &str) -> Option<GlobalTrafficPeriods> {
    let mut out = GlobalTrafficPeriods::default();
    let mut dir = "";
    let mut seen_any = false;
    for raw in stdout.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("GLOBAL::IN:") {
            dir = "in";
            seen_any = true;
            continue;
        }
        if line.starts_with("GLOBAL::OUT:") {
            dir = "out";
            seen_any = true;
            continue;
        }
        let Some((key, val)) = line.split_once(':') else {
            continue;
        };
        let bytes = parse_byte_size(val);
        match (dir, key.trim()) {
            ("in", "m5") => out.m5_down = bytes,
            ("out", "m5") => out.m5_up = bytes,
            ("in", "m60") => out.m60_down = bytes,
            ("out", "m60") => out.m60_up = bytes,
            ("in", "h24") => out.h24_down = bytes,
            ("out", "h24") => out.h24_up = bytes,
            ("in", "today") => out.today_down = bytes,
            ("out", "today") => out.today_up = bytes,
            ("in", "thisMonth") => out.month_down = bytes,
            ("out", "thisMonth") => out.month_up = bytes,
            ("in", "total") => out.total_down = bytes,
            ("out", "total") => out.total_up = bytes,
            _ => {}
        }
    }
    if seen_any { Some(out) } else { None }
}

#[allow(dead_code)]
pub fn fetch_global_traffic_periods() -> Option<GlobalTrafficPeriods> {
    if mihomo::is_mihomo_backend() {
        return mihomo::fetch_global_traffic_periods();
    }
    if !has_surge_cli() {
        return None;
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["dump", "traffic-stat", "GLOBAL"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_global_traffic_periods(&String::from_utf8_lossy(&output.stdout))
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct ProcessTrafficBreakdown {
    pub today: Vec<AppTrafficGroup>,
    pub month: Vec<AppTrafficGroup>,
    pub today_app_count: usize,
    pub month_app_count: usize,
    pub today_total_bytes: u64,
    pub month_total_bytes: u64,
}

pub fn display_process_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return "未知进程".to_string();
    }
    if let Some(pos) = trimmed.rfind(['/', '\\']) {
        let base = &trimmed[pos + 1..];
        let clean = base.strip_suffix(".app").unwrap_or(base);
        if clean.eq_ignore_ascii_case("node") && trimmed.to_lowercase().contains("raycast") {
            return "node (Raycast)".to_string();
        }
        return clean.to_string();
    }
    trimmed.strip_suffix(".app").unwrap_or(trimmed).to_string()
}

pub fn rule_process_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.ends_with(".app/") || trimmed.ends_with(".app") {
        let mut s = trimmed.to_string();
        if !s.ends_with('/') {
            s.push('/');
        }
        return s;
    }
    if let Some(pos) = trimmed.rfind(['/', '\\']) {
        return trimmed[pos + 1..].to_string();
    }
    trimmed.to_string()
}

fn parse_up_down_pair(rest: &str) -> (u64, u64) {
    let mut up = 0u64;
    let mut down = 0u64;
    for part in rest.split(',') {
        let p = part.trim();
        if let Some(v) = p.strip_prefix("Up ") {
            up = parse_byte_size(v);
        } else if let Some(v) = p.strip_prefix("Down ") {
            down = parse_byte_size(v);
        }
    }
    (up, down)
}

fn build_breakdown_groups(
    raw_map: HashMap<String, HashMap<String, (u64, u64)>>,
) -> (Vec<AppTrafficGroup>, usize, u64) {
    let mut groups: Vec<AppTrafficGroup> = raw_map
        .into_iter()
        .filter_map(|(process, host_map)| {
            let mut total_up = 0u64;
            let mut total_down = 0u64;
            let mut hosts: Vec<HostTrafficStat> = host_map
                .into_iter()
                .filter_map(|(host, (up, down))| {
                    let sum = up.saturating_add(down);
                    if sum == 0 {
                        return None;
                    }
                    total_up = total_up.saturating_add(up);
                    total_down = total_down.saturating_add(down);
                    Some(HostTrafficStat {
                        host,
                        hits: 0,
                        up_bytes: up,
                        down_bytes: down,
                    })
                })
                .collect();
            let total = total_up.saturating_add(total_down);
            if total == 0 {
                return None;
            }
            hosts.sort_by(|a, b| {
                b.total_bytes()
                    .cmp(&a.total_bytes())
                    .then_with(|| a.host.cmp(&b.host))
            });
            hosts.truncate(8);
            Some(AppTrafficGroup {
                process,
                total_hits: 0,
                up_bytes: total_up,
                down_bytes: total_down,
                hosts,
            })
        })
        .collect();

    groups.sort_by(|a, b| {
        b.total_bytes()
            .cmp(&a.total_bytes())
            .then_with(|| a.process.cmp(&b.process))
    });
    let app_count = groups.len();
    let total_bytes: u64 = groups.iter().map(|g| g.total_bytes()).sum();
    groups.truncate(24);
    (groups, app_count, total_bytes)
}

pub fn parse_process_host_breakdown(stdout: &str) -> ProcessTrafficBreakdown {
    let mut today_map: HashMap<String, HashMap<String, (u64, u64)>> = HashMap::new();
    let mut month_map: HashMap<String, HashMap<String, (u64, u64)>> = HashMap::new();
    let mut cur_process = String::new();
    let mut cur_host = String::new();

    for raw in stdout.lines() {
        if raw.trim().is_empty() {
            continue;
        }
        if !raw.starts_with(' ') {
            if let Some(p) = raw.trim().strip_suffix(':') {
                cur_process = p.trim().to_string();
                cur_host.clear();
            }
            continue;
        }
        if raw.starts_with("  ") && !raw.starts_with("    ") {
            if let Some(h) = raw.trim().strip_suffix(':') {
                cur_host = h.trim().to_string();
            }
            continue;
        }
        if cur_process.is_empty() || cur_host.is_empty() {
            continue;
        }
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("Today:") {
            let (up, down) = parse_up_down_pair(rest);
            if up > 0 || down > 0 {
                let entry = today_map
                    .entry(cur_process.clone())
                    .or_default()
                    .entry(cur_host.clone())
                    .or_insert((0, 0));
                entry.0 = entry.0.saturating_add(up);
                entry.1 = entry.1.saturating_add(down);
            }
        } else if let Some(rest) = trimmed.strip_prefix("This month:") {
            let (up, down) = parse_up_down_pair(rest);
            if up > 0 || down > 0 {
                let entry = month_map
                    .entry(cur_process.clone())
                    .or_default()
                    .entry(cur_host.clone())
                    .or_insert((0, 0));
                entry.0 = entry.0.saturating_add(up);
                entry.1 = entry.1.saturating_add(down);
            }
        }
    }

    let (today, today_app_count, today_total_bytes) = build_breakdown_groups(today_map);
    let (month, month_app_count, month_total_bytes) = build_breakdown_groups(month_map);

    ProcessTrafficBreakdown {
        today,
        month,
        today_app_count,
        month_app_count,
        today_total_bytes,
        month_total_bytes,
    }
}

pub fn fetch_process_host_breakdown() -> ProcessTrafficBreakdown {
    if mihomo::is_mihomo_backend() {
        return mihomo::fetch_process_host_breakdown();
    }
    if !has_surge_cli() {
        return ProcessTrafficBreakdown::default();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["dump", "traffic-stat-breakdown", "process", "host"])
        .output()
    else {
        return ProcessTrafficBreakdown::default();
    };
    if !output.status.success() {
        return ProcessTrafficBreakdown::default();
    }
    parse_process_host_breakdown(&String::from_utf8_lossy(&output.stdout))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DnsLatencyReport {
    pub samples_ms: Vec<u32>,
    pub min_ms: u32,
    pub median_ms: u32,
    pub max_ms: u32,
    pub avg_ms: u32,
}

pub fn parse_dns_latency(stdout: &str) -> Option<DnsLatencyReport> {
    let mut samples_ms = Vec::new();
    let mut min_ms = None;
    let mut median_ms = None;
    let mut max_ms = None;
    let mut avg_ms = None;

    for raw in stdout.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((_, rest)) = trimmed.split_once(':') {
            if trimmed.starts_with("Recent DNS lookups") {
                for item in rest.split(',') {
                    if let Ok(v) = item.trim().parse::<u32>() {
                        samples_ms.push(v);
                    }
                }
                continue;
            }
        }
        if trimmed.starts_with("Min ") {
            for part in trimmed.split(',') {
                let p = part.trim();
                let parse_num =
                    |s: &str| s.trim().trim_end_matches("ms").trim().parse::<u32>().ok();
                if let Some(rest) = p.strip_prefix("Min ") {
                    min_ms = parse_num(rest);
                } else if let Some(rest) = p.strip_prefix("median ") {
                    median_ms = parse_num(rest);
                } else if let Some(rest) = p.strip_prefix("max ") {
                    max_ms = parse_num(rest);
                } else if let Some(rest) = p.strip_prefix("average ") {
                    avg_ms = parse_num(rest);
                }
            }
        }
    }

    if samples_ms.is_empty() {
        return None;
    }

    let mut sorted = samples_ms.clone();
    sorted.sort_unstable();
    let calc_min = *sorted.first().unwrap_or(&0);
    let calc_max = *sorted.last().unwrap_or(&0);
    let calc_median = sorted[sorted.len() / 2];
    let calc_avg =
        (samples_ms.iter().map(|&v| v as u64).sum::<u64>() / samples_ms.len() as u64) as u32;

    Some(DnsLatencyReport {
        samples_ms,
        min_ms: min_ms.unwrap_or(calc_min),
        median_ms: median_ms.unwrap_or(calc_median),
        max_ms: max_ms.unwrap_or(calc_max),
        avg_ms: avg_ms.unwrap_or(calc_avg),
    })
}

pub fn fetch_dns_latency() -> Option<DnsLatencyReport> {
    if mihomo::is_mihomo_backend() {
        return mihomo::fetch_dns_latency();
    }
    if !has_surge_cli() {
        return None;
    }
    let output = Command::new(SURGE_CLI_PATH)
        .args(["dump", "dns-lookup-times"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_dns_latency(&stdout)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleUsageStat {
    pub rule_type: Option<RuleType>,
    pub value: String,
    pub raw_rule: String,
    pub hits: u64,
}

pub fn parse_rule_usage(stdout: &str) -> Vec<RuleUsageStat> {
    let mut out = Vec::new();
    for raw in stdout.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("Rule usage") {
            continue;
        }
        let Some((count_str, rest)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        let Ok(hits) = count_str.trim().parse::<u64>() else {
            continue;
        };
        let raw_rule = rest.trim();
        if raw_rule.is_empty() {
            continue;
        }
        let (rule_type, value) = match raw_rule.split_once(',') {
            Some((kind, val)) => (
                RuleType::from_surge_keyword(kind),
                val.trim().trim_matches('"').to_string(),
            ),
            None => (None, raw_rule.to_string()),
        };
        out.push(RuleUsageStat {
            rule_type,
            value,
            raw_rule: raw_rule.to_string(),
            hits,
        });
    }
    out.sort_by(|a, b| {
        b.hits
            .cmp(&a.hits)
            .then_with(|| a.raw_rule.cmp(&b.raw_rule))
    });
    out
}

pub fn fetch_rule_usage() -> Vec<RuleUsageStat> {
    if mihomo::is_mihomo_backend() {
        return mihomo::fetch_rule_usage();
    }
    if !has_surge_cli() {
        return Vec::new();
    }
    let Ok(output) = Command::new(SURGE_CLI_PATH)
        .args(["dump", "rule-usage"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_rule_usage(&stdout)
}

#[allow(dead_code)]
pub fn match_rule_hits(usage: &[RuleUsageStat], rule: &OverrideRule) -> u64 {
    let target = rule.value.trim().trim_end_matches('/').to_lowercase();
    if target.is_empty() {
        return 0;
    }
    usage
        .iter()
        .filter(|u| {
            u.rule_type == Some(rule.rule_type)
                && u.value.trim().trim_end_matches('/').to_lowercase() == target
        })
        .map(|u| u.hits)
        .sum()
}

pub fn build_rule_hits_index(usage: &[RuleUsageStat]) -> HashMap<(RuleType, String), u64> {
    let mut map = HashMap::with_capacity(usage.len());
    for u in usage {
        let Some(rt) = u.rule_type else {
            continue;
        };
        let key = u.value.trim().trim_end_matches('/').to_lowercase();
        if !key.is_empty() {
            *map.entry((rt, key)).or_insert(0) += u.hits;
        }
    }
    map
}


#[cfg(test)]
mod traffic_tests {
    use super::*;

    #[test]
    fn parses_byte_sizes_and_formats_cleanly() {
        assert_eq!(parse_byte_size("306 B"), 306);
        assert_eq!(parse_byte_size("15 KB"), 15 * 1024);
        assert_eq!(parse_byte_size("50 KB/s"), 50 * 1024);
        assert_eq!(parse_byte_size("1.5 MB"), (1.5 * 1024.0 * 1024.0) as u64);
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(15 * 1024), "15.0 KB");
        assert_eq!(format_bytes(2 * 1024 * 1024), "2.0 MB");
        assert_eq!(format_rate(50 * 1024), "50.0 KB/s");
    }

    #[test]
    fn aggregates_recent_traffic_bytes_per_app_and_host() {
        let sample = "\
Recent requests:
#1 [2026/12/18 15:42] <cloudd> HTTPS gateway.icloud.com.cn:443 (Up: 4 KB, Down: 954 KB)
#2 [2026/12/18 15:42] <cloudd> HTTPS gateway.icloud.com.cn:443 (Up: 2 KB, Down: 46 KB)
#3 [2026/12/18 15:35] <WeChat> HTTPS 14.17.79.82:443 (msg-frontier.feishu.cn) (Up: 1 KB, Down: 2 KB)
";
        let snap = parse_recent_traffic_snapshot(sample);
        assert_eq!(snap.request_count, 3);
        assert_eq!(snap.time_span_label(), "15:35–15:42");
        let groups = snap.groups;
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].process, "cloudd");
        assert_eq!(groups[0].total_hits, 2);
        assert_eq!(groups[0].up_bytes, 6 * 1024);
        assert_eq!(groups[0].down_bytes, 1000 * 1024);
        assert_eq!(groups[0].hosts[0].host, "gateway.icloud.com.cn");
        assert_eq!(groups[1].process, "WeChat");
        assert_eq!(groups[1].hosts[0].host, "msg-frontier.feishu.cn");
    }

    #[test]
    fn parses_global_traffic_summary() {
        let sample = "\
Started: 2026-12-17 14:43:40 +08:00

Interfaces:
  en0: In 2.00 GB (50 KB/s), Out 512 MB (10 KB/s)
  lo0: In 31 KB (0 B/s), Out 24 KB (0 B/s)

Policies:
  DIRECT: In 1.00 GB (0 B/s), Out 100 MB (0 B/s), Tests 1 KB
  HK-01: In 1.00 GB (50 KB/s), Out 412 MB (10 KB/s), Tests 1 KB
";
        let s = parse_traffic_summary(sample);
        assert_eq!(s.down_rate_bps, 50 * 1024);
        assert_eq!(s.up_rate_bps, 10 * 1024);
        assert_eq!(s.total_down_bytes, 2 * 1024 * 1024 * 1024);
        assert_eq!(s.direct_bytes, (1024 + 100) * 1024 * 1024);
        assert_eq!(s.proxy_bytes, (1024 + 412) * 1024 * 1024);
    }

    #[test]
    fn parses_hourly_traffic_and_groups_top_policies() {
        let sample = "\
Today by hour (local time):
  09:00  Total 24.8 MB, DIRECT 1.3 MB, Proxied 23.5 MB
  10:00  Total 1.10 GB, DIRECT 54.3 MB, Proxied 1.05 GB
  11:00  Total 1.91 GB, DIRECT 1.74 GB, Proxied 169.3 MB

Today by policy:
  DIRECT: 2.27 GB
  🇭🇰 香港 01丨1x HK: 2.16 GB
  🇺🇸 美国-纽约 01丨1x US: 1.60 GB
  🇸🇬 新加坡 01: 122.9 MB
  DNS Relay US: 6.6 MB
  Node:With:Colon: 10 KB
";
        let report = parse_hourly_traffic(sample);
        assert_eq!(report.hours.len(), 3);
        assert_eq!(report.hours[0].hour, "09:00");
        assert_eq!(report.peak_hour().map(|h| h.hour.as_str()), Some("11:00"));
        assert_eq!(report.policies.len(), 6);
        assert_eq!(report.policies[5].policy, "Node:With:Colon");
        assert_eq!(report.policies[5].bytes, 10 * 1024);

        let grouped = report.top_policies_grouped(4);
        assert_eq!(grouped.len(), 4);
        assert_eq!(grouped[0].policy, "DIRECT");
        assert_eq!(grouped[3].policy, "其他节点");
    }

    #[test]
    fn parses_dns_latency_samples_and_summary() {
        let sample = "\
Recent DNS lookups (ms, oldest first): 279, 401, 353, 319, 268
Min 268 ms, median 319 ms, max 401 ms, average 344 ms
";
        let report = parse_dns_latency(sample).expect("dns latency report");
        assert_eq!(report.samples_ms, vec![279, 401, 353, 319, 268]);
        assert_eq!(report.min_ms, 268);
        assert_eq!(report.median_ms, 319);
        assert_eq!(report.max_ms, 401);
        assert_eq!(report.avg_ms, 344);
    }

    #[test]
    fn parses_rule_usage_and_matches_override_rules() {
        let sample = "\
Rule usage since the last periodic collection:
      79  RULE-SET,https://example.com/ChinaMax.list
      59  DOMAIN-SUFFIX,github.com
       7  PROCESS-NAME,/Applications/Antigravity.app/
       1  DOMAIN-KEYWORD,gemini
";
        let stats = parse_rule_usage(sample);
        assert_eq!(stats.len(), 4);
        assert_eq!(stats[0].hits, 79);
        assert_eq!(stats[0].rule_type, None);
        assert_eq!(stats[1].rule_type, Some(RuleType::DomainSuffix));
        assert_eq!(stats[1].value, "github.com");

        let r1 = OverrideRule {
            id: 1,
            rule_type: RuleType::DomainSuffix,
            value: "github.com".to_string(),
            group: "Proxy".to_string(),
            extra_flags: String::new(),
            enabled: true,
            note: String::new(),
        };
        let r2 = OverrideRule {
            id: 2,
            rule_type: RuleType::ProcessName,
            value: "/Applications/Antigravity.app".to_string(),
            group: "AI".to_string(),
            extra_flags: String::new(),
            enabled: true,
            note: String::new(),
        };
        assert_eq!(match_rule_hits(&stats, &r1), 59);
        assert_eq!(match_rule_hits(&stats, &r2), 7);
    }

    #[test]
    fn parses_global_periods_and_process_host_breakdown() {
        let global = "\
GLOBAL::IN:
  m5: 5.7 MB
  m60: 147.9 MB
  h24: 5.98 GB
  today: 5.44 GB
  thisMonth: 142.57 GB
  total: 217.31 GB
GLOBAL::OUT:
  m5: 46.6 MB
  m60: 447.3 MB
  h24: 2.58 GB
  today: 2.06 GB
  thisMonth: 36.86 GB
  total: 54.45 GB
";
        let g = parse_global_traffic_periods(global).expect("global periods");
        assert!(g.today_total() > 7 * 1024 * 1024 * 1024);
        assert!(g.month_total() > 170 * 1024 * 1024 * 1024);
        assert!(g.m60_total() > 500 * 1024 * 1024);

        let breakdown = "\
/Applications/汽水音乐.app/:
  douyinvod.com:
    Today: Up 46 KB, Down 216.9 MB
    This month: Up 318 KB, Down 1.57 GB
/Users/demo/.local/bin/agy:
  googleapis.com:
    Today: Up 500 MB, Down 600 MB
    This month: Up 1.0 GB, Down 2.0 GB
";
        let b = parse_process_host_breakdown(breakdown);
        assert_eq!(b.today_app_count, 2);
        assert_eq!(b.today[0].process, "/Users/demo/.local/bin/agy");
        assert_eq!(display_process_name(&b.today[0].process), "agy");
        assert_eq!(rule_process_value(&b.today[0].process), "agy");
        assert_eq!(display_process_name(&b.today[1].process), "汽水音乐");
        assert_eq!(
            rule_process_value(&b.today[1].process),
            "/Applications/汽水音乐.app/"
        );
    }

    #[test]
    fn parses_full_traffic_stat_db_across_all_windows() {
        let sample = "\
GLOBAL::IN:
  m5: 10 MB
  m60: 100 MB
  today: 5.0 GB
  thisMonth: 100 GB
  total: 200 GB
GLOBAL::OUT:
  m5: 5 MB
  m60: 50 MB
  today: 2.0 GB
  thisMonth: 20 GB
  total: 50 GB
DIRECT [POLICY-NAME::abc::IN]:
  m5: 4 MB
  today: 2.0 GB
DIRECT [POLICY-NAME::abc::OUT]:
  m5: 1 MB
  today: 500 MB
🇭🇰 香港 01 [POLICY-NAME::def::IN]:
  m5: 6 MB
  today: 3.0 GB
🇭🇰 香港 01 [POLICY-NAME::def::OUT]:
  m5: 4 MB
  today: 1.5 GB
PROCESS::/Applications/Doubao.app/::IN:
  m5: 8 MB
  today: 1.2 GB
PROCESS::/Applications/Doubao.app/::OUT:
  m5: 2 MB
  today: 300 MB
PROCESS::/Users/demo/.local/bin/agy::IN:
  m5: 1 MB
  today: 600 MB
PROCESS::/Users/demo/.local/bin/agy::OUT:
  m5: 4 MB
  today: 500 MB
";
        let db = parse_traffic_stat_db(sample);
        assert_eq!(db.global_pair(TrafficWindow::M5).total(), 15 * 1024 * 1024);
        assert_eq!(
            db.global_pair(TrafficWindow::Today).total(),
            7 * 1024 * 1024 * 1024
        );
        let (direct_m5, proxy_m5) = db.direct_vs_proxy(TrafficWindow::M5);
        assert_eq!(direct_m5, 5 * 1024 * 1024);
        assert_eq!(proxy_m5, 10 * 1024 * 1024);
        let (procs, count, _) = db.top_processes(TrafficWindow::M5, 10);
        assert_eq!(count, 2);
        assert_eq!(procs[0].0, "/Applications/Doubao.app/");
        assert_eq!(procs[1].0, "/Users/demo/.local/bin/agy");
    }

    #[test]
    fn slices_hourly_traffic_by_datazoom_fraction() {
        let hours: Vec<HourlyTrafficPoint> = (0..12)
            .map(|h| HourlyTrafficPoint {
                hour: format!("{h:02}:00"),
                total_bytes: (h as u64 + 1) * 100,
                direct_bytes: (h as u64 + 1) * 30,
                proxied_bytes: (h as u64 + 1) * 70,
            })
            .collect();
        let report = HourlyTrafficReport {
            hours,
            policies: Vec::new(),
        };

        let (full_pts, full_sum) = report.slice_by_fraction(0.0, 1.0).unwrap();
        assert_eq!(full_pts.len(), 12);
        assert!(full_sum.is_full_day);
        assert_eq!(full_sum.matched_window, Some(TrafficWindow::Today));

        // Middle historical slice (not ending at latest hour)
        let (mid_pts, mid_sum) = report.slice_by_fraction(0.27, 0.55).unwrap();
        assert_eq!(mid_pts.first().unwrap().hour, "03:00");
        assert_eq!(mid_pts.last().unwrap().hour, "06:00");
        assert!(!mid_sum.ends_at_latest);
        assert_eq!(mid_sum.matched_window, None);
        assert_eq!(mid_sum.total_bytes, 400 + 500 + 600 + 700);
        assert_eq!(mid_sum.direct_bytes, 120 + 150 + 180 + 210);
        assert_eq!(mid_sum.proxied_bytes, 280 + 350 + 420 + 490);

        // Trailing 6h slice anchored to latest hour
        let (tail_pts, tail_sum) = report.slice_by_fraction(0.55, 1.0).unwrap();
        assert_eq!(tail_pts.len(), 6);
        assert!(tail_sum.ends_at_latest);
        assert_eq!(tail_sum.matched_window, Some(TrafficWindow::H6));
    }
}
