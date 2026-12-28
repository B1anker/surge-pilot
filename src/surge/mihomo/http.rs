use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Creates a process command without flashing a console window on Windows.
pub fn quiet_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

#[derive(Clone, Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json<T: serde::de::DeserializeOwned>(&self) -> Result<T, String> {
        serde_json::from_slice(&self.body).map_err(|e| format!("解析 mihomo JSON 失败: {e}"))
    }
}

/// Percent-encodes a single URL path segment (safe for Chinese group names like `小飞象`).
pub fn encode_path_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Percent-encodes a URL query parameter value.
pub fn encode_query_value(input: &str) -> String {
    encode_path_segment(input)
}

/// Executes an HTTP request against the mihomo External Controller.
///
/// Uses a direct `TcpStream` HTTP/1.1 client for `http://` URLs (zero external deps,
/// works offline and on Windows/macOS/Linux), and falls back to `curl` for `https://`.
pub fn request(
    base_url: &str,
    secret: Option<&str>,
    method: &str,
    path_and_query: &str,
    json_body: Option<&str>,
    timeout: Duration,
) -> Result<HttpResponse, String> {
    let trimmed_base = base_url.trim().trim_end_matches('/');
    let full_url = if path_and_query.starts_with('/') {
        format!("{trimmed_base}{path_and_query}")
    } else {
        format!("{trimmed_base}/{path_and_query}")
    };

    let parsed = url::Url::parse(&full_url).map_err(|e| format!("无效的 mihomo API 地址: {e}"))?;
    match parsed.scheme() {
        "http" => request_http_tcp(&parsed, secret, method, json_body, timeout),
        "https" => request_via_curl(&full_url, secret, method, json_body, timeout),
        other => Err(format!("不支持的协议: {other}")),
    }
}

fn request_http_tcp(
    parsed: &url::Url,
    secret: Option<&str>,
    method: &str,
    json_body: Option<&str>,
    timeout: Duration,
) -> Result<HttpResponse, String> {
    let host = parsed.host_str().ok_or("mihomo API 缺少主机名")?;
    let port = parsed.port_or_known_default().unwrap_or(80);
    let addr = format!("{host}:{port}")
        .to_socket_addrs()
        .map_err(|e| format!("无法解析 mihomo 地址 {host}:{port}: {e}"))?
        .next()
        .ok_or_else(|| format!("无法解析 mihomo 地址 {host}:{port}"))?;

    let mut stream = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| format!("无法连接 mihomo API ({host}:{port}): {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let mut target = parsed.path().to_string();
    if target.is_empty() {
        target.push('/');
    }
    if let Some(q) = parsed.query() {
        target.push('?');
        target.push_str(q);
    }

    let body_bytes = json_body.map(str::as_bytes).unwrap_or(&[]);
    let mut req = format!(
        "{method} {target} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\nAccept: application/json\r\n"
    );
    if let Some(tok) = secret.map(str::trim).filter(|s| !s.is_empty()) {
        req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
    }
    if !body_bytes.is_empty() || matches!(method, "PUT" | "POST" | "PATCH") {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("发送请求失败: {e}"))?;
    if !body_bytes.is_empty() {
        stream
            .write_all(body_bytes)
            .map_err(|e| format!("发送请求体失败: {e}"))?;
    }
    let _ = stream.flush();

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("读取 mihomo 响应失败: {e}"))?;

    parse_http_response(&raw)
}

fn parse_http_response(raw: &[u8]) -> Result<HttpResponse, String> {
    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("mihomo 返回了无效的 HTTP 响应")?;
    let header_text = String::from_utf8_lossy(&raw[..header_end]);
    let mut lines = header_text.lines();
    let status_line = lines.next().ok_or("缺少 HTTP 状态行")?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("无法解析 HTTP 状态码: {status_line}"))?;

    let mut is_chunked = false;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
            {
                is_chunked = true;
            }
        }
    }

    let body_slice = &raw[header_end + 4..];
    let body = if is_chunked {
        decode_chunked(body_slice)?
    } else {
        body_slice.to_vec()
    };

    Ok(HttpResponse { status, body })
}

fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let Some(crlf) = data.windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_line = String::from_utf8_lossy(&data[..crlf]);
        let hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(hex, 16)
            .map_err(|_| format!("无效的 chunk 长度: {size_line}"))?;
        data = &data[crlf + 2..];
        if size == 0 {
            break;
        }
        if data.len() < size {
            out.extend_from_slice(data);
            break;
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size..];
        if data.starts_with(b"\r\n") {
            data = &data[2..];
        }
    }
    Ok(out)
}

fn request_via_curl(
    full_url: &str,
    secret: Option<&str>,
    method: &str,
    json_body: Option<&str>,
    timeout: Duration,
) -> Result<HttpResponse, String> {
    let secs = timeout.as_secs().max(1).to_string();
    let mut cmd = quiet_command(crate::platform::curl_bin());
    cmd.stdin(Stdio::null());
    cmd.args([
        "-sS",
        "--max-time",
        &secs,
        "-X",
        method,
        "-w",
        "\n%{http_code}",
    ]);
    if let Some(tok) = secret.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.args(["-H", &format!("Authorization: Bearer {tok}")]);
    }
    if let Some(body) = json_body {
        cmd.args(["-H", "Content-Type: application/json", "-d", body]);
    }
    cmd.arg(full_url);

    let out = cmd
        .output()
        .map_err(|e| format!("调用 curl 请求 mihomo API 失败: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "HTTPS 请求 mihomo API 失败".into()
        } else {
            err
        });
    }
    let stdout = out.stdout;
    let Some(nl) = stdout.iter().rposition(|&b| b == b'\n') else {
        return Err("无法解析 curl 响应状态码".into());
    };
    let code_str = String::from_utf8_lossy(&stdout[nl + 1..]).trim().to_string();
    let status: u16 = code_str
        .parse()
        .map_err(|_| format!("无效的 HTTP 状态码: {code_str}"))?;
    Ok(HttpResponse {
        status,
        body: stdout[..nl].to_vec(),
    })
}

/// Downloads remote text (e.g. Surge `#!include` payloads) following redirects over
/// http/https only, requesting Surge-formatted output and enforcing a byte cap.
pub fn fetch_remote_text(
    full_url: &str,
    timeout: Duration,
    max_bytes: usize,
) -> Result<String, String> {
    let parsed = url::Url::parse(full_url).map_err(|e| format!("无效的远程引用 URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("不支持的远程引用协议: {}", parsed.scheme()));
    }
    let secs = timeout.as_secs().max(1).to_string();
    let cap = max_bytes.to_string();
    let (stdout, status) = {
        let mut last_err = String::new();
        let mut attempt_out = None;
        for attempt in 0..2 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(800));
            }
            let mut cmd = quiet_command(crate::platform::curl_bin());
            let out = cmd
                .stdin(Stdio::null())
                .args([
                    "-sS",
                    "-L",
                    "--max-redirs",
                    "5",
                    "--proto",
                    "=http,https",
                    "--proto-redir",
                    "=http,https",
                    "--max-time",
                    &secs,
                    "--max-filesize",
                    &cap,
                    "-A",
                    "Surge/5.10",
                    "-w",
                    "\n%{http_code}",
                    full_url,
                ])
                .output()
                .map_err(|e| format!("调用 curl 下载远程引用失败: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                last_err = if err.is_empty() {
                    format!("下载远程引用失败（exit {:?}）", out.status.code())
                } else {
                    err
                };
                continue;
            }
            let stdout = out.stdout;
            let Some(nl) = stdout.iter().rposition(|&b| b == b'\n') else {
                last_err = "无法解析 curl 下载响应".into();
                continue;
            };
            let status: u16 = match String::from_utf8_lossy(&stdout[nl + 1..]).trim().parse() {
                Ok(s) => s,
                Err(_) => {
                    last_err = "无效的 HTTP 状态码".to_string();
                    continue;
                }
            };
            let retryable = matches!(status, 401 | 403 | 429 | 500..=599);
            let body = stdout[..nl].to_vec();
            attempt_out = Some((body, status, retryable));
            if (200..300).contains(&status) || !retryable {
                break;
            }
        }
        let Some((body, status, _)) = attempt_out else {
            return Err(if last_err.is_empty() {
                "下载远程引用失败".into()
            } else {
                last_err
            });
        };
        (body, status)
    };
    if !(200..300).contains(&status) {
        return Err(format!("远程引用返回 HTTP {status}"));
    }
    let body = &stdout[..];
    if body.len() > max_bytes {
        return Err(format!("远程引用内容过大（超过 {max_bytes} 字节），已拒绝"));
    }
    let text = String::from_utf8_lossy(body).into_owned();
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn encodes_utf8_path_segments() {
        assert_eq!(encode_path_segment("AI"), "AI");
        assert_eq!(encode_path_segment("小飞象"), "%E5%B0%8F%E9%A3%9E%E8%B1%A1");
        assert_eq!(encode_path_segment("DNS Relay"), "DNS%20Relay");
    }

    #[test]
    fn handles_chunked_and_auth_over_tcp() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(req.contains("GET /version HTTP/1.1"));
            assert!(req.contains("Authorization: Bearer s3cr3t"));
            let body = r#"{"version":"v1.19.0"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).unwrap();
        });

        let resp = request(
            &format!("http://{addr}"),
            Some("s3cr3t"),
            "GET",
            "/version",
            None,
            Duration::from_secs(2),
        )
        .unwrap();
        handle.join().unwrap();
        assert_eq!(resp.status, 200);
        let val: serde_json::Value = resp.json().unwrap();
        assert_eq!(val["version"], "v1.19.0");
    }
}
