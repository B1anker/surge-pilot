use super::*;
use std::{collections::BTreeSet, io::Write, net::IpAddr, os::unix::fs::DirBuilderExt};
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
}
fn records(text: &str, remote: bool) -> Vec<Entry> {
    text.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let line = line.trim();
            let disabled = line.starts_with(OFF);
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
            })
        })
        .collect()
}
fn domain(name: &str) -> Res<String> {
    let s = name.trim().to_ascii_lowercase();
    let bare = s.strip_prefix("*.").unwrap_or(&s);
    if !bare.contains('.')
        || bare.len() > 253
        || bare.parse::<IpAddr>().is_ok()
        || bare.split('.').any(|l| {
            l.is_empty()
                || l.len() > 63
                || l.starts_with('-')
                || l.ends_with('-')
                || !l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Err("请输入完整域名，可用 *.example.com".into());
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
        let (text, parent) = source()?;
        parse(text, parent, &cli(&["profile", "section", "get", "Host"])?)
    }
    pub fn edit(&self, ids: &BTreeSet<usize>, edit: Edit) -> Res<String> {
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
            let name = domain(&name)?;
            if name.ends_with(".ts.net")
                || self
                    .entries
                    .iter()
                    .any(|e| e.name.eq_ignore_ascii_case(&name))
            {
                return Err("已有同名记录或受保护域名".into());
            }
            let pos = self
                .entries
                .iter()
                .filter(|e| !e.remote && e.name.starts_with("*.") && name.ends_with(&e.name[1..]))
                .map(|e| e.index)
                .min()
                .unwrap_or(lines.len());
            lines.insert(pos, format!("{name} = {target}"));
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
    pub fn apply(&self, next: String) -> Res<Self> {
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
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&snap)
            .map_err(io)?;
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
}
pub fn lookup(raw: &str) -> Res<String> {
    let q = domain(raw)?;
    if q.starts_with("*.") {
        return Err("请输入具体主机名，如 www.taobao.com".into());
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
}
