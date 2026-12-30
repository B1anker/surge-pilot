use super::*;
use std::{
    collections::{BTreeSet, HashMap},
    io::Write,
    net::IpAddr,
    time::{Duration, Instant},
};
type Res<T> = Result<T, String>;
const FILE: &str = "SurgePilot-Host.dconf";
const OFF: &str = "# pilot-off: ";
const PROFILE: &str = "AI - DNS Proxy";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub index: usize,
    pub name: String,
    pub target: String,
    pub enabled: bool,
    pub remote: bool,
    pub section: Option<String>,
}
impl Entry {
    pub fn protected(&self) -> bool {
        self.name.ends_with(".ts.net") || self.target == "server:100.100.100.100"
    }
}
#[derive(Clone)]
pub struct Hosts {
    pub entries: Vec<Entry>,
    pub text: String,
    parent: Vec<u8>,
    mihomo_path: Option<PathBuf>,
}

fn clean_section_header(line: &str) -> Option<String> {
    let body = line.strip_prefix('#')?.trim();
    if body.is_empty()
        || body.starts_with("===")
        || body.starts_with("---")
        || body.starts_with("pilot-off:")
        || body.starts_with('!')
    {
        return None;
    }
    Some(body.to_string())
}

fn records(text: &str, remote: bool) -> Vec<Entry> {
    let mut current_section: Option<String> = None;
    text.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let line = line.trim();
            if line.is_empty() {
                current_section = None;
                return None;
            }
            let disabled = line.starts_with(OFF);
            if !disabled && line.starts_with('#') {
                if let Some(sec) = clean_section_header(line) {
                    current_section = Some(sec);
                } else if line.contains("===") {
                    current_section = None;
                }
                return None;
            }
            if disabled && remote {
                return None;
            }
            let s = line
                .strip_prefix(OFF)
                .unwrap_or(line)
                .split('#')
                .next()?
                .trim();
            let (k, v) = s.split_once('=')?;
            Some(Entry {
                index,
                name: k.trim().into(),
                target: v.trim().into(),
                enabled: !disabled,
                remote,
                section: if remote {
                    None
                } else {
                    current_section.clone()
                },
            })
        })
        .collect()
}
fn domain(name: &str, allow_wildcard_tld: bool) -> Res<String> {
    let s = name.trim().to_ascii_lowercase();
    let (wildcard, bare) = match s.strip_prefix("*.") {
        Some(rest) => (true, rest),
        None => (false, s.as_str()),
    };
    let valid_labels = !bare.is_empty()
        && bare.len() <= 253
        && bare.parse::<IpAddr>().is_err()
        && bare.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        });
    let has_valid_structure = if wildcard && allow_wildcard_tld {
        bare.contains('.') || (bare.len() >= 2 && bare.bytes().all(|c| c.is_ascii_alphabetic()))
    } else {
        bare.contains('.')
    };
    if !valid_labels || !has_valid_structure {
        return Err(if allow_wildcard_tld {
            "请输入完整域名，可用 *.example.com 或 *.cn".into()
        } else {
            "固定 IP 映射请输入完整域名，可用 *.example.com（不允许劫持整个顶级域）".into()
        });
    }
    Ok(s)
}
pub enum Edit {
    Set(String, String),
    Enable(bool),
    Remove,
}
fn parse(text: String, parent: Vec<u8>, effective: &str) -> Res<Hosts> {
    if !text.starts_with("[Host]\n") || text.contains("#!include") || text.contains("\n[") {
        return Err("Host 文件结构异常".into());
    }
    let mut entries = records(&text, false);
    let all = records(effective, true);
    let active = entries.iter().filter(|e| e.enabled).collect::<Vec<_>>();
    if all.len() < active.len()
        || active
            .iter()
            .zip(&all)
            .any(|(a, b)| a.name != b.name || a.target != b.target)
    {
        return Err("Host 文件与 Surge 当前加载内容不一致".into());
    }
    let count = active.len();
    entries.extend(all.into_iter().skip(count));
    Ok(Hosts {
        entries,
        text,
        parent,
        mihomo_path: None,
    })
}
fn cli(args: &[&str]) -> Res<String> {
    let out = Command::new(SURGE_CLI_PATH)
        .args(args)
        .output()
        .map_err(|_| "无法运行 Surge")?;
    if !out.status.success() {
        return Err("Surge 操作失败".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
fn profiles() -> PathBuf {
    support().parent().unwrap().join("Surge/Profiles")
}
fn main_file() -> PathBuf {
    profiles().join(format!("{PROFILE}.conf"))
}
fn io(_: std::io::Error) -> String {
    "无法读写 Host 文件或备份".into()
}
fn atomic(path: &Path, text: &str) -> Res<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(io)?;
    temp.write_all(text.as_bytes()).map_err(io)?;
    temp.as_file().sync_all().map_err(io)?;
    temp.persist(path).map_err(|_| "原子替换失败")?;
    Ok(())
}
fn source() -> Res<(String, Vec<u8>)> {
    if get_live_active_profile_name().as_deref() != Some(PROFILE) {
        return Err("请先切回 AI - DNS Proxy".into());
    }
    let path = profiles().join(FILE);
    let parent = fs::read(main_file()).map_err(io)?;
    if !String::from_utf8_lossy(&parent).contains("\n[Host]\n#!include SurgePilot-Host.dconf\n")
        || !fs::symlink_metadata(&path).map_err(io)?.is_file()
    {
        return Err("Host 引用已变化".into());
    }
    Ok((fs::read_to_string(path).map_err(io)?, parent))
}
impl Hosts {
    pub fn load() -> Res<Self> {
        if super::mihomo::is_mihomo_backend() {
            return Self::load_mihomo();
        }
        let (text, parent) = source()?;
        parse(text, parent, &cli(&["profile", "section", "get", "Host"])?)
    }

    pub fn load_mihomo() -> Res<Self> {
        let path = super::mihomo::config_file_path();
        if !path.is_file() {
            return Err(format!(
                "未找到 mihomo 配置文件（{}），请将 config.yaml 放到该目录或设置 MIHOMO_CONFIG_DIR",
                path.display()
            ));
        }
        let text = fs::read_to_string(&path).map_err(io)?;
        let entries = super::mihomo::yaml::parse_mihomo_hosts(&text);
        Ok(Hosts {
            entries,
            text,
            parent: Vec::new(),
            mihomo_path: Some(path),
        })
    }

    pub fn local_sections(&self) -> Vec<String> {
        let mut out = Vec::new();
        for e in &self.entries {
            if e.remote || e.protected() {
                continue;
            }
            if let Some(ref sec) = e.section {
                if !out.iter().any(|s| s == sec) {
                    out.push(sec.clone());
                }
            }
        }
        out
    }

    pub fn edit(&self, ids: &BTreeSet<usize>, edit: Edit) -> Res<String> {
        self.edit_with_section(ids, edit, None)
    }

    pub fn edit_in_section(
        &self,
        ids: &BTreeSet<usize>,
        edit: Edit,
        target_section: Option<&str>,
    ) -> Res<String> {
        let cleaned = target_section.map(str::trim).filter(|s| !s.is_empty());
        self.edit_with_section(ids, edit, Some(cleaned))
    }

    fn edit_with_section(
        &self,
        ids: &BTreeSet<usize>,
        edit: Edit,
        section_override: Option<Option<&str>>,
    ) -> Res<String> {
        if self.mihomo_path.is_some() {
            return super::mihomo::yaml::edit_mihomo_hosts(&self.text, &self.entries, ids, edit);
        }
        let mut lines = self.text.lines().map(String::from).collect::<Vec<_>>();
        let target = if let Edit::Set(_, raw) = &edit {
            let ip = raw
                .strip_prefix("server:")
                .unwrap_or(raw)
                .parse::<IpAddr>()
                .map_err(|_| "请输入有效 DNS 或固定 IP 地址")?;
            if ip.is_unspecified() || raw == "server:100.100.100.100" {
                return Err("请检查地址，MagicDNS 已单独保护".into());
            }
            format!(
                "{}{}",
                if raw.starts_with("server:") {
                    "server:"
                } else {
                    ""
                },
                ip
            )
        } else {
            String::new()
        };
        if ids.is_empty() {
            let Edit::Set(name, _) = edit else {
                return Err("请先选择本地规则".into());
            };
            let name = domain(&name, target.starts_with("server:"))?;
            if name.ends_with(".ts.net")
                || self
                    .entries
                    .iter()
                    .any(|e| e.name.eq_ignore_ascii_case(&name))
            {
                return Err("已有同名记录或受保护域名".into());
            }
            let new_line = format!("{name} = {target}");
            if let Some(Some(sec)) = section_override {
                let sec_entries: Vec<&Entry> = self
                    .entries
                    .iter()
                    .filter(|e| !e.remote && e.section.as_deref() == Some(sec))
                    .collect();
                if let Some(last) = sec_entries.last() {
                    let pos = sec_entries
                        .iter()
                        .filter(|e| e.name.starts_with("*.") && name.ends_with(&e.name[1..]))
                        .map(|e| e.index)
                        .min()
                        .unwrap_or(last.index + 1);
                    lines.insert(pos, new_line);
                } else {
                    if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                        lines.push(String::new());
                    }
                    lines.push(format!("# {sec}"));
                    lines.push(new_line);
                }
            } else {
                let pos = self
                    .entries
                    .iter()
                    .filter(|e| !e.remote && e.name.starts_with("*.") && name.ends_with(&e.name[1..]))
                    .map(|e| e.index)
                    .min()
                    .unwrap_or(lines.len());
                if pos == lines.len()
                    && section_override == Some(None)
                    && lines.last().is_some_and(|l| !l.trim().is_empty())
                    && self
                        .entries
                        .iter()
                        .rev()
                        .find(|e| !e.remote)
                        .is_some_and(|e| e.section.is_some())
                {
                    lines.push(String::new());
                    lines.push(new_line);
                } else {
                    lines.insert(pos, new_line);
                }
            }
        } else if ids.len() == 1
            && matches!(edit, Edit::Set(_, _))
            && let Some(target_section) = section_override
        {
            let old_id = *ids.iter().next().unwrap();
            let e = self
                .entries
                .iter()
                .find(|e| !e.remote && e.index == old_id)
                .ok_or("记录已变化")?;
            if e.protected() {
                return Err("MagicDNS 受保护".into());
            }
            let original = lines[old_id]
                .strip_prefix(OFF)
                .unwrap_or(&lines[old_id])
                .to_owned();
            let note = original
                .split_once('#')
                .map(|(_, s)| format!(" #{s}"))
                .unwrap_or_default();
            let updated_line = format!(
                "{}{} = {target}{note}",
                if e.enabled { "" } else { OFF },
                e.name
            );
            if target_section == e.section.as_deref() {
                lines[old_id] = updated_line;
            } else {
                lines.remove(old_id);
                let adjust = |idx: usize| if idx > old_id { idx - 1 } else { idx };
                if let Some(sec) = target_section {
                    let sec_entries: Vec<&Entry> = self
                        .entries
                        .iter()
                        .filter(|other| {
                            !other.remote
                                && other.index != old_id
                                && other.section.as_deref() == Some(sec)
                        })
                        .collect();
                    if let Some(last) = sec_entries.last() {
                        let pos = sec_entries
                            .iter()
                            .filter(|other| {
                                other.name.starts_with("*.") && e.name.ends_with(&other.name[1..])
                            })
                            .map(|other| adjust(other.index))
                            .min()
                            .unwrap_or(adjust(last.index) + 1);
                        lines.insert(pos, updated_line);
                    } else {
                        if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                            lines.push(String::new());
                        }
                        lines.push(format!("# {sec}"));
                        lines.push(updated_line);
                    }
                } else {
                    if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                        lines.push(String::new());
                    }
                    lines.push(updated_line);
                }
            }
        } else {
            for id in ids.iter().rev() {
                let e = self
                    .entries
                    .iter()
                    .find(|e| !e.remote && e.index == *id)
                    .ok_or("记录已变化")?;
                if e.protected() {
                    return Err("MagicDNS 受保护".into());
                }
                let original = lines[*id]
                    .strip_prefix(OFF)
                    .unwrap_or(&lines[*id])
                    .to_owned();
                match &edit {
                    Edit::Remove => {
                        lines.remove(*id);
                    }
                    Edit::Enable(enabled) => {
                        lines[*id] = format!("{}{original}", if *enabled { "" } else { OFF })
                    }
                    Edit::Set(_, _) => {
                        let note = original
                            .split_once('#')
                            .map(|(_, s)| format!(" #{s}"))
                            .unwrap_or_default();
                        lines[*id] = format!(
                            "{}{} = {target}{note}",
                            if e.enabled { "" } else { OFF },
                            e.name
                        );
                    }
                }
            }
        }
        Ok(lines.join("\n") + "\n")
    }
    pub fn preview_with_text(&self, next_text: String) -> Res<Self> {
        if self.mihomo_path.is_some() {
            let entries = super::mihomo::yaml::parse_mihomo_hosts(&next_text);
            return Ok(Self {
                entries,
                text: next_text,
                parent: Vec::new(),
                mihomo_path: self.mihomo_path.clone(),
            });
        }
        if !next_text.starts_with("[Host]\n")
            || next_text.contains("#!include")
            || next_text.contains("\n[")
        {
            return Err("Host 草稿结构异常".into());
        }
        let mut entries = records(&next_text, false);
        entries.extend(self.entries.iter().filter(|e| e.remote).cloned());
        Ok(Self {
            entries,
            text: next_text,
            parent: self.parent.clone(),
            mihomo_path: None,
        })
    }

    pub fn upsert_draft(&self, domain_raw: &str, target_raw: &str) -> Res<String> {
        let clean = domain(domain_raw, target_raw.trim().starts_with("server:"))?;
        if clean.ends_with(".ts.net") {
            return Err("MagicDNS 域名受保护，不可覆盖".into());
        }
        if let Some(existing) = self
            .entries
            .iter()
            .find(|e| !e.remote && e.name.eq_ignore_ascii_case(&clean))
        {
            if existing.protected() {
                return Err("MagicDNS 受保护".into());
            }
            let ids = BTreeSet::from([existing.index]);
            self.edit(&ids, Edit::Set(clean, target_raw.to_string()))
        } else {
            self.edit(&BTreeSet::new(), Edit::Set(clean, target_raw.to_string()))
        }
    }

    pub fn apply(&self, next: String) -> Res<Self> {
        if let Some(ref mihomo_path) = self.mihomo_path {
            return self.apply_mihomo(mihomo_path, next);
        }
        let dir = support();
        let lock = fs::File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(dir.join(".lock"))
            .map_err(io)?;
        lock.try_lock().map_err(|_| "有其他配置正在写入")?;
        let stale = || -> Res<()> {
            let (t, p) = source()?;
            if t != self.text || p != self.parent {
                return Err("配置已变化，请重新读取".into());
            }
            Ok(())
        };
        stale()?;
        if next == self.text {
            return Err("没有变更".into());
        }
        let snap = dir.join("backups").join(format!(
            "Host_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        crate::platform::create_private_dir(&snap, true).map_err(io)?;
        atomic(&snap.join(FILE), &self.text)?;
        let path = profiles().join(FILE);
        let main = main_file();
        let reload = |expected: &str| -> Res<Self> {
            cli(&["--check", main.to_str().ok_or("路径无效")?])?;
            cli(&["reload"])?;
            let loaded = Self::load()?;
            if loaded.text != expected
                || loaded.parent != self.parent
                || loaded
                    .entries
                    .iter()
                    .filter(|e| e.remote)
                    .map(|e| (&e.name, &e.target))
                    .ne(self
                        .entries
                        .iter()
                        .filter(|e| e.remote)
                        .map(|e| (&e.name, &e.target)))
            {
                return Err("Host 读回不符".into());
            }
            Ok(loaded)
        };
        stale()?;
        atomic(&path, &next)?;
        match reload(&next) {
            Ok(v) => Ok(v),
            Err(_) => {
                if source().is_ok_and(|(v, p)| v == next && p == self.parent)
                    && atomic(&path, &self.text).is_ok()
                    && reload(&self.text).is_ok()
                {
                    Err("校验失败，已恢复原 Host 配置".into())
                } else {
                    Err("回滚未确认，请检查备份并重新读取".into())
                }
            }
        }
    }

    fn apply_mihomo(&self, path: &Path, next: String) -> Res<Self> {
        let dir = support();
        crate::platform::create_private_dir(&dir, true).map_err(io)?;
        let lock = fs::File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(dir.join(".lock"))
            .map_err(io)?;
        lock.try_lock().map_err(|_| "有其他配置正在写入")?;
        let current_disk = fs::read_to_string(path).map_err(io)?;
        if current_disk != self.text {
            return Err("YAML 配置已被外部修改，请重新读取".into());
        }
        if next == self.text {
            return Err("没有变更".into());
        }
        let snap = dir.join("backups").join(format!(
            "Host_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        crate::platform::create_private_dir(&snap, true).map_err(io)?;
        let fname = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("config.yaml");
        atomic(&snap.join(fname), &self.text)?;
        atomic(path, &next)?;

        if super::mihomo::is_api_reachable() {
            if let Err(err) = super::mihomo::reload_config(path) {
                let _ = atomic(path, &self.text);
                let _ = super::mihomo::reload_config(path);
                return Err(format!("mihomo 重载失败，已自动恢复原配置：{err}"));
            }
        }
        let entries = super::mihomo::yaml::parse_mihomo_hosts(&next);
        Ok(Self {
            entries,
            text: next,
            parent: Vec::new(),
            mihomo_path: Some(path.to_path_buf()),
        })
    }
}
#[allow(dead_code)]
pub fn lookup(raw: &str) -> Res<String> {
    let q = domain(raw, false)?;
    if q.starts_with("*.") {
        return Err("请输入具体主机名，如 www.taobao.com".into());
    }
    if super::mihomo::is_mihomo_backend() {
        let (ips, ms) = super::mihomo::query_dns_ips(&q)?;
        if ips.is_empty() {
            return Err("mihomo 没有返回解析结果".into());
        }
        return Ok(format!("{q}　A: {}　Duration: {ms}ms", ips.join(", ")));
    }
    let info = cli(&["dns", "lookup", &q])?;
    let show = info
        .lines()
        .filter(|l| {
            l.starts_with("A: ")
                || l.starts_with("AAAA: ")
                || l.starts_with("Server: ")
                || l.starts_with("Duration: ")
        })
        .filter(|l| !l.contains("(none)"))
        .collect::<Vec<_>>();
    if show.is_empty() {
        return Err("没有解析结果".into());
    }
    Ok(format!("{q}　{}", show.join("　")))
}

// -----------------------------------------------------------------------------
// Collapsible Rule-Group Tree Builder for Host Entries
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum HostTreeItem {
    Single(Entry),
    Group {
        key: String,
        title: String,
        target: String,
        entries: Vec<Entry>,
    },
}

fn infer_domain_family(name: &str) -> Option<&'static str> {
    let bare = name.trim().trim_start_matches("*.").to_ascii_lowercase();
    if [
        "jianying.com",
        "bytedance.com",
        "bytetos.com",
        "byteimg.com",
        "vlabstatic.com",
        "ibytedapm.com",
        "ibytedapm.net",
        "zijieapi.com",
        "douyin.com",
        "douyinpic.com",
        "douyinvod.com",
        "douyincdn.com",
        "douyinstatic.com",
        "pstatp.com",
        "snssdk.com",
        "volccdn.com",
        "feishupkg.net",
        "feishucdn.net",
        "feishu.cn",
    ]
    .iter()
    .any(|d| bare == *d || bare.ends_with(&format!(".{d}")))
    {
        return Some("字节系分流组");
    }
    if [
        "taobao.com",
        "tmall.com",
        "alicdn.com",
        "alikunlun.com",
        "tbcdn.cn",
        "alipay.com",
        "alipayobjects.com",
        "aliyun.com",
    ]
    .iter()
    .any(|d| bare == *d || bare.ends_with(&format!(".{d}")))
    {
        return Some("阿里系分流组");
    }
    if [
        "qq.com",
        "wechat.com",
        "weixin.qq.com",
        "gtimg.cn",
        "qpic.cn",
        "qlogo.cn",
        "idqqimg.com",
        "myqcloud.com",
        "cdn-go.cn",
    ]
    .iter()
    .any(|d| bare == *d || bare.ends_with(&format!(".{d}")))
    {
        return Some("腾讯系分流组");
    }
    if ["baidu.com", "bdstatic.com", "bdimg.com", "bcebos.com"]
        .iter()
        .any(|d| bare == *d || bare.ends_with(&format!(".{d}")))
    {
        return Some("百度系分流组");
    }
    if ["bilibili.com", "hdslb.com", "bilivideo.com", "biliapi.net"]
        .iter()
        .any(|d| bare == *d || bare.ends_with(&format!(".{d}")))
    {
        return Some("B 站分流组");
    }
    None
}

fn root_domain_suffix(name: &str) -> Option<String> {
    let bare = name.trim().trim_start_matches("*.").to_ascii_lowercase();
    let parts: Vec<&str> = bare.split('.').collect();
    if parts.len() >= 2 {
        Some(format!(
            "{}.{}",
            parts[parts.len() - 2],
            parts[parts.len() - 1]
        ))
    } else {
        None
    }
}

pub fn group_host_entries(entries: &[Entry]) -> Vec<HostTreeItem> {
    struct Bucket {
        key: String,
        title: String,
        target: String,
        items: Vec<Entry>,
    }

    let mut order: Vec<Option<String>> = Vec::new();
    let mut singles: Vec<Entry> = Vec::new();
    let mut buckets: HashMap<String, Bucket> = HashMap::new();

    for e in entries {
        if e.protected() {
            singles.push(e.clone());
            order.push(None);
            continue;
        }

        let (key, title, target) = if e.remote {
            let root = root_domain_suffix(&e.name).unwrap_or_else(|| e.name.clone());
            (
                format!("remote::{root}"),
                format!("{root} 远程组"),
                "远程映射".to_string(),
            )
        } else if let Some(ref sec) = e.section {
            (
                format!("sec::{sec}::{}", e.target),
                sec.clone(),
                e.target.clone(),
            )
        } else if let Some(fam) = infer_domain_family(&e.name) {
            (
                format!("fam::{fam}::{}", e.target),
                fam.to_string(),
                e.target.clone(),
            )
        } else if let Some(server) = e.target.strip_prefix("server:") {
            (
                format!("dns::{server}"),
                format!("指定 DNS · {server}"),
                e.target.clone(),
            )
        } else {
            singles.push(e.clone());
            order.push(None);
            continue;
        };

        if let Some(bucket) = buckets.get_mut(&key) {
            bucket.items.push(e.clone());
        } else {
            buckets.insert(
                key.clone(),
                Bucket {
                    key: key.clone(),
                    title,
                    target,
                    items: vec![e.clone()],
                },
            );
            order.push(Some(key));
        }
    }

    let mut out = Vec::new();
    let mut single_iter = singles.into_iter();
    for slot in order {
        match slot {
            None => {
                if let Some(e) = single_iter.next() {
                    out.push(HostTreeItem::Single(e));
                }
            }
            Some(key) => {
                if let Some(mut bucket) = buckets.remove(&key) {
                    if bucket.items.len() >= 2 {
                        out.push(HostTreeItem::Group {
                            key: bucket.key,
                            title: bucket.title,
                            target: bucket.target,
                            entries: bucket.items,
                        });
                    } else if let Some(one) = bucket.items.pop() {
                        out.push(HostTreeItem::Single(one));
                    }
                }
            }
        }
    }
    out
}

// -----------------------------------------------------------------------------
// Live Multi-Upstream DNS Diagnosis + GeoIP + Surge Rule Match Trace
// -----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedIp {
    pub ip: String,
    pub record_type: String,
    pub location: String,
    pub latency_ms: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpstreamProbe {
    pub id: String,
    pub label: String,
    pub server_ip: Option<String>,
    pub latency_ms: Option<u32>,
    pub ips: Vec<String>,
    pub ttl_secs: Option<u32>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DnsDiagnosis {
    pub domain: String,
    pub resolved_ips: Vec<ResolvedIp>,
    pub cname_chain: Vec<String>,
    pub surge_server: String,
    pub surge_duration_ms: Option<u32>,
    pub ttl_secs: Option<u32>,
    pub upstreams: Vec<UpstreamProbe>,
    pub host_match_name: Option<String>,
    pub host_match_target: Option<String>,
    pub host_match_remote: bool,
    pub surge_rule: Option<RouteExplain>,
}

pub fn normalize_diag_domain(raw: &str) -> Res<String> {
    let mut s = raw.trim().to_ascii_lowercase();
    if let Some((_, rest)) = s.split_once("://") {
        s = rest.to_string();
    }
    if let Some((host, _)) = s.split_once('/') {
        s = host.to_string();
    }
    if let Some((host, _)) = s.split_once(':') {
        s = host.to_string();
    }
    s = s.trim_start_matches("*.").trim_end_matches('.').to_string();
    domain(&s, false)
}

pub fn match_host_entry<'a>(entries: &'a [Entry], query: &str) -> Option<&'a Entry> {
    let q = query.trim().to_ascii_lowercase();
    // Prefer enabled exact match, then enabled wildcard match (local before remote)
    if let Some(e) = entries
        .iter()
        .find(|e| e.enabled && !e.remote && e.name.eq_ignore_ascii_case(&q))
    {
        return Some(e);
    }
    if let Some(e) = entries.iter().find(|e| {
        e.enabled
            && !e.remote
            && e.name.starts_with("*.")
            && (q == e.name[2..].to_ascii_lowercase()
                || q.ends_with(&format!(".{}", e.name[2..].to_ascii_lowercase())))
    }) {
        return Some(e);
    }
    entries.iter().find(|e| {
        e.enabled
            && e.remote
            && (e.name.eq_ignore_ascii_case(&q)
                || (e.name.starts_with("*.")
                    && (q == e.name[2..].to_ascii_lowercase()
                        || q.ends_with(&format!(".{}", e.name[2..].to_ascii_lowercase())))))
    })
}

#[derive(Default, Debug, PartialEq, Eq)]
struct ParsedSurgeLookup {
    a_ips: Vec<String>,
    aaaa_ips: Vec<String>,
    server: String,
    cname_chain: Vec<String>,
    duration_ms: Option<u32>,
    ttl_secs: Option<u32>,
}

fn parse_surge_dns_lookup(stdout: &str) -> ParsedSurgeLookup {
    let mut out = ParsedSurgeLookup::default();
    for raw in stdout.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("A:") {
            let val = rest.trim();
            if val != "(none)" && !val.is_empty() {
                for ip in val.split(',') {
                    let ip = ip.trim();
                    if ip.parse::<IpAddr>().is_ok() {
                        out.a_ips.push(ip.to_string());
                    }
                }
            }
        } else if let Some(rest) = line.strip_prefix("AAAA:") {
            let val = rest.trim();
            if val != "(none)" && !val.is_empty() {
                for ip in val.split(',') {
                    let ip = ip.trim();
                    if ip.parse::<IpAddr>().is_ok() {
                        out.aaaa_ips.push(ip.to_string());
                    }
                }
            }
        } else if let Some(rest) = line.strip_prefix("Server:") {
            out.server = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("Path:") {
            out.cname_chain = rest
                .split("->")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        } else if let Some(rest) = line.strip_prefix("Duration:") {
            let num = rest.trim().trim_end_matches("ms").trim();
            if let Ok(ms) = num.parse::<f64>() {
                out.duration_ms = Some(ms.round().max(1.0) as u32);
            }
        } else if let Some(rest) = line.strip_prefix("Expires in:") {
            let num = rest.trim().trim_end_matches('s').trim();
            if let Ok(sec) = num.parse::<f64>() {
                out.ttl_secs = Some(sec.round().max(0.0) as u32);
            }
        }
    }
    out
}

#[cfg(test)]
fn parse_dig_output(stdout: &str) -> (Vec<String>, Option<u32>, Option<u32>) {
    let mut ips = Vec::new();
    let mut ttl_secs: Option<u32> = None;
    let mut query_ms: Option<u32> = None;

    for raw in stdout.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix(";; Query time:") {
            let num = rest.trim().split_whitespace().next().unwrap_or("");
            if let Ok(ms) = num.parse::<u32>() {
                query_ms = Some(ms.max(1));
            }
            continue;
        }
        if line.starts_with(';') {
            continue;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 5 && (cols[3] == "A" || cols[3] == "AAAA") {
            if let Ok(ttl) = cols[1].parse::<u32>() {
                ttl_secs = Some(match ttl_secs {
                    Some(prev) => prev.min(ttl),
                    None => ttl,
                });
            }
            if cols[4].parse::<IpAddr>().is_ok() {
                ips.push(cols[4].to_string());
            }
        }
    }
    (ips, ttl_secs, query_ms)
}

fn probe_udp_dns(server_ip: &str, label: &str, query: &str) -> UpstreamProbe {
    match crate::platform::query_udp_dns_a(server_ip, query, Duration::from_secs(2)) {
        Ok((ips, ttl_secs, latency_ms)) => UpstreamProbe {
            id: server_ip.to_string(),
            label: label.to_string(),
            server_ip: Some(server_ip.to_string()),
            latency_ms: Some(latency_ms),
            ips,
            ttl_secs,
            error: None,
        },
        Err(err) => UpstreamProbe {
            id: server_ip.to_string(),
            label: label.to_string(),
            server_ip: Some(server_ip.to_string()),
            latency_ms: None,
            ips: Vec::new(),
            ttl_secs: None,
            error: Some(err),
        },
    }
}

fn parse_doh_json(body: &str) -> (Vec<String>, Option<u32>) {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(body) else {
        return (Vec::new(), None);
    };
    let mut ips = Vec::new();
    let mut ttl_secs: Option<u32> = None;
    if let Some(arr) = val.get("Answer").and_then(|v| v.as_array()) {
        for item in arr {
            let rtype = item.get("type").and_then(|v| v.as_u64()).unwrap_or(0);
            if rtype == 1 || rtype == 28 {
                if let Some(data) = item.get("data").and_then(|v| v.as_str()) {
                    if data.parse::<IpAddr>().is_ok() {
                        ips.push(data.to_string());
                    }
                }
                if let Some(ttl) = item.get("TTL").and_then(|v| v.as_u64()) {
                    let t = ttl as u32;
                    ttl_secs = Some(match ttl_secs {
                        Some(prev) => prev.min(t),
                        None => t,
                    });
                }
            }
        }
    }
    (ips, ttl_secs)
}

fn probe_doh(query: &str) -> UpstreamProbe {
    let endpoints = [
        (
            "DoH (AliDNS)",
            format!("https://dns.alidns.com/resolve?name={query}&type=A"),
        ),
        (
            "DoH (Cloudflare)",
            format!("https://cloudflare-dns.com/dns-query?name={query}&type=A"),
        ),
    ];
    for (label, url) in endpoints {
        let started = Instant::now();
        let out = crate::platform::quiet_command(crate::platform::curl_bin())
            .args([
                "-sS",
                "--max-time",
                "2",
                "-H",
                "accept: application/dns-json",
                &url,
            ])
            .output();
        let elapsed_ms = started.elapsed().as_millis().max(1) as u32;
        if let Ok(o) = out {
            if o.status.success() {
                let body = String::from_utf8_lossy(&o.stdout);
                let (ips, ttl_secs) = parse_doh_json(&body);
                if !ips.is_empty() {
                    return UpstreamProbe {
                        id: "doh".to_string(),
                        label: label.to_string(),
                        server_ip: None,
                        latency_ms: Some(elapsed_ms),
                        ips,
                        ttl_secs,
                        error: None,
                    };
                }
            }
        }
    }
    UpstreamProbe {
        id: "doh".to_string(),
        label: "DoH (Ali / Cloudflare)".to_string(),
        server_ip: None,
        latency_ms: None,
        ips: Vec::new(),
        ttl_secs: None,
        error: Some("超时".to_string()),
    }
}

fn classify_local_ip(ip_str: &str) -> Option<&'static str> {
    let Ok(ip) = ip_str.parse::<IpAddr>() else {
        return None;
    };
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            if v4.is_loopback() {
                Some("本地回环 (Loopback)")
            } else if o[0] == 100 && (o[1] & 0b1100_0000) == 64 {
                Some("Tailscale / CGNAT 内网")
            } else if v4.is_private() {
                Some("局域网内网 (RFC1918)")
            } else {
                None
            }
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                Some("本地回环 (IPv6)")
            } else if (v6.segments()[0] & 0xfe00) == 0xfc00 {
                Some("本地私有 IPv6 (ULA)")
            } else {
                None
            }
        }
    }
}

fn parse_ip_geo_batch(body: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(body) else {
        return map;
    };
    for item in arr {
        if item.get("status").and_then(|v| v.as_str()) != Some("success") {
            continue;
        }
        let Some(query) = item.get("query").and_then(|v| v.as_str()) else {
            continue;
        };
        let country = item.get("country").and_then(|v| v.as_str()).unwrap_or("");
        let region = item
            .get("regionName")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let city = item.get("city").and_then(|v| v.as_str()).unwrap_or("");
        let org = item
            .get("org")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| item.get("isp").and_then(|v| v.as_str()))
            .unwrap_or("");

        let mut geo = String::new();
        if !country.is_empty() {
            geo.push_str(country);
        }
        if !region.is_empty() && region != country {
            geo.push_str(region);
        }
        if !city.is_empty() && city != region && !city.starts_with(region) {
            geo.push_str(city);
        }
        let label = if !geo.is_empty() && !org.is_empty() {
            format!("{geo} · {org}")
        } else if !geo.is_empty() {
            geo
        } else if !org.is_empty() {
            org.to_string()
        } else {
            "公网地址".to_string()
        };
        map.insert(query.to_string(), label);
    }
    map
}

fn fetch_ip_geolocations(ips: &[String]) -> HashMap<String, String> {
    let public_ips: Vec<&String> = ips
        .iter()
        .filter(|ip| classify_local_ip(ip).is_none())
        .take(6)
        .collect();
    if public_ips.is_empty() {
        return HashMap::new();
    }
    let Ok(payload) = serde_json::to_string(&public_ips) else {
        return HashMap::new();
    };
    let Ok(out) = crate::platform::quiet_command(crate::platform::curl_bin())
        .args([
            "-sS",
            "--max-time",
            "2",
            "-X",
            "POST",
            "http://ip-api.com/batch?fields=status,query,country,regionName,city,isp,org&lang=zh-CN",
            "-d",
            &payload,
        ])
        .output()
    else {
        return HashMap::new();
    };
    if !out.status.success() {
        return HashMap::new();
    }
    parse_ip_geo_batch(&String::from_utf8_lossy(&out.stdout))
}

pub fn diagnose_domain(raw: &str, entries: &[Entry]) -> Res<DnsDiagnosis> {
    let q = normalize_diag_domain(raw)?;
    let matched = match_host_entry(entries, &q).cloned();
    let custom_server = matched
        .as_ref()
        .and_then(|e| e.target.strip_prefix("server:"))
        .filter(|ip| *ip != "223.5.5.5" && *ip != "119.29.29.29" && *ip != "100.100.100.100")
        .map(str::to_string);

    let q_ref = q.as_str();
    let (surge_lookup, surge_rule, ali_probe, dnspod_probe, doh_probe, custom_probe) =
        std::thread::scope(|s| {
            let t_surge = s.spawn(move || {
                if super::mihomo::is_mihomo_backend() {
                    if let Ok((ips, ms)) = super::mihomo::query_dns_ips(q_ref) {
                        let (a_ips, aaaa_ips): (Vec<String>, Vec<String>) =
                            ips.into_iter().partition(|ip| !ip.contains(':'));
                        return ParsedSurgeLookup {
                            a_ips,
                            aaaa_ips,
                            server: "mihomo DNS".to_string(),
                            cname_chain: Vec::new(),
                            duration_ms: Some(ms),
                            ttl_secs: None,
                        };
                    }
                    return ParsedSurgeLookup::default();
                }
                cli(&["dns", "lookup", q_ref])
                    .ok()
                    .map(|out| parse_surge_dns_lookup(&out))
                    .unwrap_or_default()
            });
            let t_rule = s.spawn(move || explain_domain_via_cli(q_ref).ok());
            let t_ali = s.spawn(move || probe_udp_dns("223.5.5.5", "223.5.5.5", q_ref));
            let t_dnspod = s.spawn(move || probe_udp_dns("119.29.29.29", "119.29.29.29", q_ref));
            let t_doh = s.spawn(move || probe_doh(q_ref));
            let t_custom = custom_server
                .as_deref()
                .map(|ip| s.spawn(move || probe_udp_dns(ip, ip, q_ref)));

            (
                t_surge.join().unwrap_or_default(),
                t_rule.join().ok().flatten(),
                t_ali.join().ok(),
                t_dnspod.join().ok(),
                t_doh.join().ok(),
                t_custom.and_then(|h| h.join().ok()),
            )
        });

    let mut upstreams = Vec::new();
    if let Some(p) = custom_probe {
        upstreams.push(p);
    }
    if let Some(p) = ali_probe {
        upstreams.push(p);
    }
    if let Some(p) = dnspod_probe {
        upstreams.push(p);
    }
    if let Some(p) = doh_probe {
        upstreams.push(p);
    }

    // Collect distinct IPs (prefer Surge lookup results, fallback to fastest upstream)
    let mut raw_ips: Vec<(String, String)> = Vec::new();
    let mut seen = BTreeSet::new();
    for ip in &surge_lookup.a_ips {
        if seen.insert(ip.clone()) {
            raw_ips.push((ip.clone(), "A".to_string()));
        }
    }
    for ip in &surge_lookup.aaaa_ips {
        if seen.insert(ip.clone()) {
            raw_ips.push((ip.clone(), "AAAA".to_string()));
        }
    }
    if raw_ips.is_empty() {
        for up in &upstreams {
            for ip in &up.ips {
                if seen.insert(ip.clone()) {
                    let kind = if ip.contains(':') { "AAAA" } else { "A" };
                    raw_ips.push((ip.clone(), kind.to_string()));
                }
            }
            if !raw_ips.is_empty() {
                break;
            }
        }
    }
    raw_ips.truncate(5);

    let ip_list: Vec<String> = raw_ips.iter().map(|(ip, _)| ip.clone()).collect();
    let geo_map = fetch_ip_geolocations(&ip_list);

    let base_latency = surge_lookup
        .duration_ms
        .or_else(|| upstreams.iter().filter_map(|u| u.latency_ms).min());

    let resolved_ips: Vec<ResolvedIp> = raw_ips
        .into_iter()
        .map(|(ip, record_type)| {
            let location = if let Some(local) = classify_local_ip(&ip) {
                local.to_string()
            } else if let Some(geo) = geo_map.get(&ip) {
                geo.clone()
            } else {
                format!("公网 {record_type}")
            };
            ResolvedIp {
                ip,
                record_type,
                location,
                latency_ms: base_latency,
            }
        })
        .collect();

    let ttl_secs = surge_lookup
        .ttl_secs
        .filter(|&s| s > 0)
        .or_else(|| upstreams.iter().filter_map(|u| u.ttl_secs).find(|&s| s > 0))
        .or(surge_lookup.ttl_secs);

    Ok(DnsDiagnosis {
        domain: q,
        resolved_ips,
        cname_chain: surge_lookup.cname_chain,
        surge_server: surge_lookup.server,
        surge_duration_ms: surge_lookup.duration_ms,
        ttl_secs,
        upstreams,
        host_match_name: matched.as_ref().map(|e| e.name.clone()),
        host_match_target: matched.as_ref().map(|e| e.target.clone()),
        host_match_remote: matched.as_ref().is_some_and(|e| e.remote),
        surge_rule,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = "[Host]\n# preserve\n*.tail.ts.net = server:100.100.100.100\n*.example.org = server:223.5.5.5\nexample.org = server:223.5.5.5\n";
    fn load(s: &str) -> Hosts {
        parse(
            s.into(),
            vec![],
            &format!("{s}remote.example = alias.example\n"),
        )
        .unwrap()
    }
    #[test]
    fn disabled() {
        let next = load(SAMPLE)
            .edit(&BTreeSet::from([3, 4]), Edit::Enable(false))
            .unwrap();
        let h = load(&next);
        assert_eq!(h.entries.len(), 4);
        assert_eq!(h.entries.iter().filter(|r| r.remote).count(), 1);
        assert_eq!(
            h.edit(&BTreeSet::from([3, 4]), Edit::Enable(true)).unwrap(),
            SAMPLE
        )
    }
    #[test]
    fn protected() {
        let h = load(SAMPLE);
        for id in [2, 8] {
            assert!(h.edit(&BTreeSet::from([id]), Edit::Remove).is_err())
        }
        for name in [
            "x.tail.ts.net",
            "remote.example",
            "example.org",
            "a\n[Rule]",
            "*.com",
            "a.com = test",
        ] {
            assert!(
                h.edit(&BTreeSet::new(), Edit::Set(name.into(), "127.0.0.1".into()))
                    .is_err()
            )
        }
    }
    #[test]
    fn ip_and_order() {
        let new = load(SAMPLE)
            .edit(
                &BTreeSet::new(),
                Edit::Set("a.example.org".into(), "::1".into()),
            )
            .unwrap();
        assert!(new.contains("a.example.org = ::1\n*.example.org"));
        assert_eq!(
            load(&new).edit(&BTreeSet::from([3]), Edit::Remove).unwrap(),
            SAMPLE
        );
    }
    #[test]
    fn batch() {
        let h = load(SAMPLE);
        let ids = BTreeSet::from([3, 4]);
        let out = h
            .edit(&ids, Edit::Set("".into(), "server:1.1.1.1".into()))
            .unwrap();
        assert_eq!(out, SAMPLE.replace("223.5.5.5", "1.1.1.1"));
        assert!(
            h.edit(&ids, Edit::Set("".into(), "server:1.1.1.1\n[Rule]".into()))
                .is_err()
        );
        assert!(parse(SAMPLE.into(), vec![], "unrelated.com = 127.0.0.1").is_err())
    }

    #[test]
    fn groups_host_entries_by_comment_section_and_keeps_magicdns_single() {
        let text = "\
[Host]
# ===== 1. MagicDNS =====
*.taildemo01.ts.net = server:100.100.100.100
# 字节 / 剪映 / 抖音
*.jianying.com = server:223.5.5.5
jianying.com = server:223.5.5.5
*.douyin.com = server:223.5.5.5
# 阿里
*.taobao.com = server:223.5.5.5
*.tmall.com = server:223.5.5.5
";
        let h = parse(text.into(), vec![], text).unwrap();
        let tree = group_host_entries(&h.entries);
        assert_eq!(tree.len(), 3);
        assert!(matches!(&tree[0], HostTreeItem::Single(e) if e.protected()));
        assert!(
            matches!(&tree[1], HostTreeItem::Group { title, entries, .. } if title == "字节 / 剪映 / 抖音" && entries.len() == 3)
        );
        assert!(
            matches!(&tree[2], HostTreeItem::Group { title, entries, .. } if title == "阿里" && entries.len() == 2)
        );
        assert_eq!(h.local_sections(), vec!["字节 / 剪映 / 抖音", "阿里"]);

        // Insert a new domain directly into the ByteDance group.
        let added = h
            .edit_in_section(
                &BTreeSet::new(),
                Edit::Set("*.feishucdn.com".into(), "server:223.5.5.5".into()),
                Some("字节 / 剪映 / 抖音"),
            )
            .unwrap();
        let h2 = h.preview_with_text(added).unwrap();
        let feishu = h2
            .entries
            .iter()
            .find(|e| e.name == "*.feishucdn.com")
            .unwrap();
        assert_eq!(feishu.section.as_deref(), Some("字节 / 剪映 / 抖音"));

        // Add an ungrouped domain at the bottom, then move it into the ByteDance group via edit.
        let ungrouped = h2
            .edit_in_section(
                &BTreeSet::new(),
                Edit::Set("*.bytednsdoc.com".into(), "server:223.5.5.5".into()),
                None,
            )
            .unwrap();
        let h3 = h2.preview_with_text(ungrouped).unwrap();
        let doc = h3
            .entries
            .iter()
            .find(|e| e.name == "*.bytednsdoc.com")
            .unwrap();
        assert_eq!(doc.section, None);
        let moved = h3
            .edit_in_section(
                &BTreeSet::from([doc.index]),
                Edit::Set(String::new(), "server:223.5.5.5".into()),
                Some("字节 / 剪映 / 抖音"),
            )
            .unwrap();
        let h4 = h3.preview_with_text(moved).unwrap();
        let doc_moved = h4
            .entries
            .iter()
            .find(|e| e.name == "*.bytednsdoc.com")
            .unwrap();
        assert_eq!(doc_moved.section.as_deref(), Some("字节 / 剪映 / 抖音"));
    }

    #[test]
    fn upserts_host_draft_for_new_and_existing_domains() {
        let h = load(SAMPLE);
        let updated = h
            .upsert_draft("example.org", "server:119.29.29.29")
            .unwrap();
        assert!(updated.contains("example.org = server:119.29.29.29"));
        let inserted = h
            .upsert_draft("new.example.org", "server:119.29.29.29")
            .unwrap();
        assert!(inserted.contains("new.example.org = server:119.29.29.29"));
        let preview = h.preview_with_text(inserted).unwrap();
        assert!(preview.entries.iter().any(|e| e.name == "new.example.org"));

        let tld = h.upsert_draft("*.cn", "server:223.5.5.5").unwrap();
        assert!(tld.contains("*.cn = server:223.5.5.5"));
        assert!(h.upsert_draft("cn", "server:223.5.5.5").is_err());
        assert!(h.upsert_draft("*.1", "server:223.5.5.5").is_err());
    }

    #[test]
    fn parses_surge_lookup_dig_doh_and_geo_batch() {
        let surge_out = "\
Domain: jianying.com
A: 183.36.42.103, 59.42.248.103
AAAA: (none)
Server: 223.5.5.5
Path: jianying.com -> jianying.com.bytedns1.com -> 183.36.42.103
Duration: 144.67 ms
Expires in: 55.0 s
";
        let parsed = parse_surge_dns_lookup(surge_out);
        assert_eq!(parsed.a_ips, vec!["183.36.42.103", "59.42.248.103"]);
        assert_eq!(parsed.server, "223.5.5.5");
        assert_eq!(parsed.duration_ms, Some(145));
        assert_eq!(parsed.ttl_secs, Some(55));
        assert_eq!(parsed.cname_chain.len(), 3);

        let dig_out = "\
jianying.com. 60 IN CNAME foo.cdn.com.
foo.cdn.com. 15 IN A 14.215.55.54
;; Query time: 18 msec
";
        let (ips, ttl, ms) = parse_dig_output(dig_out);
        assert_eq!(ips, vec!["14.215.55.54"]);
        assert_eq!(ttl, Some(15));
        assert_eq!(ms, Some(18));

        let doh = r#"{"Answer":[{"type":5,"TTL":120,"data":"a.b."},{"type":1,"TTL":45,"data":"1.2.3.4"}]}"#;
        let (d_ips, d_ttl) = parse_doh_json(doh);
        assert_eq!(d_ips, vec!["1.2.3.4"]);
        assert_eq!(d_ttl, Some(45));

        let geo = r#"[{"status":"success","query":"14.215.55.54","country":"中国","regionName":"广东","city":"广州市","isp":"Chinanet","org":"Chinanet GD"}]"#;
        let geo_map = parse_ip_geo_batch(geo);
        assert_eq!(
            geo_map.get("14.215.55.54").map(String::as_str),
            Some("中国广东广州市 · Chinanet GD")
        );
    }

    #[test]
    fn matches_wildcard_and_exact_host_entries() {
        let h = load(SAMPLE);
        let exact = match_host_entry(&h.entries, "example.org").unwrap();
        assert_eq!(exact.name, "example.org");
        let wild = match_host_entry(&h.entries, "api.example.org").unwrap();
        assert_eq!(wild.name, "*.example.org");
    }
}
