use std::fs;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;

/// Builds a child process command that never opens a black console window on Windows.
pub fn quiet_command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Encodes a UTF-8 string as UTF-16LE Base64 (used by Windows PowerShell `-EncodedCommand`).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn base64_utf16le(input: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::with_capacity(input.len() * 2);
    for unit in input.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Returns the per-user application support directory for Surge Pilot.
///
/// Can be overridden via `SURGE_PILOT_SUPPORT_DIR` (useful for tests or portable installs).
pub fn support_dir() -> PathBuf {
    if let Some(override_dir) = std::env::var_os("SURGE_PILOT_SUPPORT_DIR") {
        let p = PathBuf::from(override_dir);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library/Application Support/Surge Pilot");
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("Surge Pilot");
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile).join("AppData\\Roaming\\Surge Pilot");
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            let p = PathBuf::from(xdg);
            if !p.as_os_str().is_empty() {
                return p.join("surge-pilot");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config/surge-pilot");
        }
    }

    PathBuf::from(".surge-pilot")
}

/// Returns the user's home directory across macOS, Windows, and Linux.
pub fn home_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

/// Creates a directory (and parents if `recursive`), restricting permissions to `0700` on Unix.
pub fn create_private_dir(path: &Path, recursive: bool) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    builder.mode(0o700);
    builder.create(path)
}

/// Recursively copies all files and subdirectories from `src` into `dst`.
pub fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    if !dst.exists() {
        create_private_dir(dst, true)?;
    }
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if file_type.is_file() {
            fs::copy(&from, &to)?;
        } else if file_type.is_symlink() {
            // Best-effort dereference copy for symlinked regular files.
            if let Ok(meta) = fs::metadata(&from) {
                if meta.is_file() {
                    fs::copy(&from, &to)?;
                } else if meta.is_dir() {
                    copy_dir_recursive(&from, &to)?;
                }
            }
        }
    }
    Ok(())
}

/// Returns the platform `curl` executable path/name.
pub fn curl_bin() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "/usr/bin/curl"
    }
    #[cfg(target_os = "windows")]
    {
        "curl.exe"
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        "curl"
    }
}

/// Human-friendly name of the native file manager for UI copy.
pub fn file_manager_name() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "Finder"
    }
    #[cfg(target_os = "windows")]
    {
        "资源管理器"
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        "文件管理器"
    }
}

/// Reveals a file or directory in the OS file manager.
pub fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("文件不存在，无法在 {} 中打开", file_manager_name()));
    }

    #[cfg(target_os = "macos")]
    {
        let status = Command::new("open")
            .arg("-R")
            .arg(path)
            .status()
            .map_err(|e| format!("无法调用 Finder: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err("Finder 打开失败".to_string())
        }
    }

    #[cfg(target_os = "windows")]
    {
        let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let arg = format!("/select,{}", target.display());
        let status = Command::new("explorer.exe")
            .arg(arg)
            .status()
            .map_err(|e| format!("无法调用资源管理器: {e}"))?;
        // explorer.exe often exits with code 1 even when opening a window succeeds.
        if status.code().is_some() {
            Ok(())
        } else {
            Err("资源管理器打开失败".to_string())
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let target = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        let status = Command::new("xdg-open")
            .arg(target)
            .status()
            .map_err(|e| format!("无法调用文件管理器: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err("文件管理器打开失败".to_string())
        }
    }
}

/// Opens a text/config file in the OS default editor.
pub fn open_in_editor(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("文件不存在，无法打开".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        let status = Command::new("open")
            .arg("-t")
            .arg(path)
            .status()
            .map_err(|e| format!("无法调用编辑器: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err("编辑器打开失败".to_string())
        }
    }

    #[cfg(target_os = "windows")]
    {
        let status = quiet_command("cmd")
            .args(["/C", "start", ""])
            .arg(path)
            .status()
            .map_err(|e| format!("无法调用编辑器: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err("编辑器打开失败".to_string())
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let status = Command::new("xdg-open")
            .arg(path)
            .status()
            .map_err(|e| format!("无法调用编辑器: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err("编辑器打开失败".to_string())
        }
    }
}

/// Returns the local UTC offset in seconds (cached for the process lifetime).
pub fn local_tz_offset_secs() -> i64 {
    static OFFSET: OnceLock<i64> = OnceLock::new();
    *OFFSET.get_or_init(|| {
        #[cfg(target_os = "windows")]
        {
            if let Ok(out) = quiet_command("powershell")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "[int][System.TimeZoneInfo]::Local.GetUtcOffset((Get-Date)).TotalSeconds",
                ])
                .output()
            {
                if out.status.success() {
                    if let Ok(secs) = String::from_utf8_lossy(&out.stdout).trim().parse::<i64>() {
                        return secs;
                    }
                }
            }
            return 8 * 3600;
        }

        #[cfg(not(target_os = "windows"))]
        {
            let Ok(out) = Command::new("date").arg("+%z").output() else {
                return 8 * 3600;
            };
            let s = String::from_utf8_lossy(&out.stdout);
            let t = s.trim();
            if t.len() == 5 {
                let sign = if t.starts_with('-') { -1 } else { 1 };
                if let (Ok(h), Ok(m)) = (t[1..3].parse::<i64>(), t[3..5].parse::<i64>()) {
                    return sign * (h * 3600 + m * 60);
                }
            }
            8 * 3600
        }
    })
}

/// Pure-Rust RFC 1035 UDP DNS A-record query.
///
/// Works identically across Windows, macOS, and Linux without requiring `/usr/bin/dig`.
/// Returns `(ips, min_ttl_secs, latency_ms)`.
pub fn query_udp_dns_a(
    server_ip: &str,
    domain: &str,
    timeout: Duration,
) -> Result<(Vec<String>, Option<u32>, u32), String> {
    let ip: IpAddr = server_ip
        .parse()
        .map_err(|_| format!("无效 DNS 地址: {server_ip}"))?;
    let bind_addr: SocketAddr = match ip {
        IpAddr::V4(_) => SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
        IpAddr::V6(_) => SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)),
    };
    let target = SocketAddr::new(ip, 53);

    let tx_id: u16 = 0x5A3C;
    let packet = build_dns_a_query(tx_id, domain)?;

    let socket = UdpSocket::bind(bind_addr).map_err(|e| format!("UDP 绑定失败: {e}"))?;
    socket
        .set_read_timeout(Some(timeout))
        .map_err(|e| format!("超时设置失败: {e}"))?;
    socket
        .set_write_timeout(Some(timeout))
        .map_err(|e| format!("超时设置失败: {e}"))?;

    let started = Instant::now();
    socket
        .send_to(&packet, target)
        .map_err(|e| format!("发送失败: {e}"))?;

    let mut buf = [0u8; 1500];
    let (len, _) = socket
        .recv_from(&mut buf)
        .map_err(|_| "超时".to_string())?;
    let elapsed_ms = started.elapsed().as_millis().max(1) as u32;

    let (ips, ttl) = parse_dns_response(&buf[..len], tx_id)?;
    Ok((ips, ttl, elapsed_ms))
}

fn build_dns_a_query(tx_id: u16, domain: &str) -> Result<Vec<u8>, String> {
    let clean = domain.trim().trim_end_matches('.');
    if clean.is_empty() || clean.len() > 253 {
        return Err("无效查询域名".into());
    }
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&tx_id.to_be_bytes());
    pkt.extend_from_slice(&0x0100u16.to_be_bytes()); // standard recursive query
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT = 1
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT
    pkt.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT

    for label in clean.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err("域名标签无效".into());
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0); // root label
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QTYPE = A
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QCLASS = IN
    Ok(pkt)
}

fn skip_dns_name(buf: &[u8], mut pos: usize) -> Option<usize> {
    let mut jumps = 0usize;
    loop {
        if pos >= buf.len() || jumps > 32 {
            return None;
        }
        let len = buf[pos];
        if len == 0 {
            return Some(pos + 1);
        }
        if (len & 0xC0) == 0xC0 {
            if pos + 2 > buf.len() {
                return None;
            }
            return Some(pos + 2);
        }
        pos += 1 + (len as usize);
        jumps += 1;
    }
}

fn parse_dns_response(buf: &[u8], expected_tx_id: u16) -> Result<(Vec<String>, Option<u32>), String> {
    if buf.len() < 12 {
        return Err("DNS 响应过短".into());
    }
    let tx_id = u16::from_be_bytes([buf[0], buf[1]]);
    if tx_id != expected_tx_id {
        return Err("DNS 响应事务 ID 不匹配".into());
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;

    let mut pos = 12usize;
    for _ in 0..qdcount {
        pos = skip_dns_name(buf, pos).ok_or("DNS 问题段解析失败")?;
        if pos + 4 > buf.len() {
            return Err("DNS 问题段截断".into());
        }
        pos += 4; // QTYPE + QCLASS
    }

    let mut ips = Vec::new();
    let mut min_ttl: Option<u32> = None;

    for _ in 0..ancount {
        pos = skip_dns_name(buf, pos).ok_or("DNS 应答名称解析失败")?;
        if pos + 10 > buf.len() {
            break;
        }
        let rtype = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let ttl = u32::from_be_bytes([buf[pos + 4], buf[pos + 5], buf[pos + 6], buf[pos + 7]]);
        let rdlength = u16::from_be_bytes([buf[pos + 8], buf[pos + 9]]) as usize;
        pos += 10;
        if pos + rdlength > buf.len() {
            break;
        }
        let rdata = &buf[pos..pos + rdlength];
        pos += rdlength;

        if rtype == 1 && rdata.len() == 4 {
            let addr = Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3]);
            ips.push(addr.to_string());
            min_ttl = Some(match min_ttl {
                Some(prev) => prev.min(ttl),
                None => ttl,
            });
        } else if rtype == 28 && rdata.len() == 16 {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(rdata);
            let addr = Ipv6Addr::from(octets);
            ips.push(addr.to_string());
            min_ttl = Some(match min_ttl {
                Some(prev) => prev.min(ttl),
                None => ttl,
            });
        }
    }

    Ok((ips, min_ttl))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_parses_dns_a_packet() {
        let query = build_dns_a_query(0x1234, "example.com").unwrap();
        assert_eq!(&query[0..2], &[0x12, 0x34]);

        // Construct a synthetic valid response echoing the question + 1 A record (93.184.216.34, TTL 120)
        let mut resp = query.clone();
        resp[2] = 0x81; // QR=1, RD=1
        resp[3] = 0x80; // RA=1, NOERROR
        resp[6] = 0x00;
        resp[7] = 0x01; // ANCOUNT = 1
        resp.extend_from_slice(&[0xC0, 0x0C]); // pointer to QNAME
        resp.extend_from_slice(&1u16.to_be_bytes()); // A
        resp.extend_from_slice(&1u16.to_be_bytes()); // IN
        resp.extend_from_slice(&120u32.to_be_bytes()); // TTL
        resp.extend_from_slice(&4u16.to_be_bytes()); // RDLENGTH
        resp.extend_from_slice(&[93, 184, 216, 34]);

        let (ips, ttl) = parse_dns_response(&resp, 0x1234).unwrap();
        assert_eq!(ips, vec!["93.184.216.34"]);
        assert_eq!(ttl, Some(120));
    }

    #[test]
    fn copy_dir_recursive_copies_nested_files() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        fs::create_dir_all(src.path().join("sub")).unwrap();
        fs::write(src.path().join("a.yaml"), "rules:\n  - MATCH,DIRECT\n").unwrap();
        fs::write(src.path().join("sub/b.txt"), "hello").unwrap();

        copy_dir_recursive(src.path(), dst.path()).unwrap();
        assert_eq!(
            fs::read_to_string(dst.path().join("a.yaml")).unwrap(),
            "rules:\n  - MATCH,DIRECT\n"
        );
        assert_eq!(fs::read_to_string(dst.path().join("sub/b.txt")).unwrap(), "hello");
    }
}
