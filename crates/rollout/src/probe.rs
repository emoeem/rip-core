//! 探活：一个不依赖 HTTP 客户端的 GET（只读状态行）。
//!
//! 为什么不用 reqwest/ureq：闸门要在**平台出问题时**还能跑。依赖越少，越不会
//! 因为"库版本不对/证书链过期"而让闸门自己先挂。这里只做三件事：TCP 连接、
//! 发一行请求、读第一行响应。够判 2xx/3xx/5xx，不够解析 JSON——也不需要。

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// 探活结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// 拿到了状态行，且在健康区间（2xx/3xx）。
    Healthy { status: u16, line: String },
    /// 拿到了状态行，但状态码不健康（4xx/5xx）。
    Unhealthy { status: u16, line: String },
    /// 连不上 / 超时 / 不是 HTTP。
    Unreachable { detail: String },
}

impl ProbeOutcome {
    pub fn is_healthy(&self) -> bool {
        matches!(self, ProbeOutcome::Healthy { .. })
    }

    pub fn status(&self) -> Option<u16> {
        match self {
            ProbeOutcome::Healthy { status, .. } | ProbeOutcome::Unhealthy { status, .. } => {
                Some(*status)
            }
            ProbeOutcome::Unreachable { .. } => None,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            ProbeOutcome::Healthy { line, .. } | ProbeOutcome::Unhealthy { line, .. } => {
                line.clone()
            }
            ProbeOutcome::Unreachable { detail } => detail.clone(),
        }
    }
}

/// `url` 形如 `127.0.0.1:7800`（也接受 `http://host:port`），`path` 形如 `/api/overview`。
///
/// `authorization` 为 `Some("Bearer …")` 时带上该头——**不落日志**，调用方负责。
pub fn http_probe(
    url: &str,
    path: &str,
    authorization: Option<&str>,
    timeout: Duration,
) -> ProbeOutcome {
    let host_port = url
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/');
    if url.starts_with("https://") {
        // 这一版只做 TCP 明文探活。要探 https，请在反代/负载均衡那一层探，
        // 或者给本工具加 TLS——不假装支持。
        return ProbeOutcome::Unreachable {
            detail: "https 未支持（只做明文 TCP 探活，请在反代层探）".to_string(),
        };
    }
    let addrs: Vec<_> = match host_port.to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(e) => {
            return ProbeOutcome::Unreachable {
                detail: format!("解析 {host_port} 失败: {e}"),
            }
        }
    };
    let Some(addr) = addrs.first().copied() else {
        return ProbeOutcome::Unreachable {
            detail: format!("{host_port} 没有可用地址"),
        };
    };
    let mut stream = match TcpStream::connect_timeout(&addr, timeout) {
        Ok(s) => s,
        Err(e) => {
            return ProbeOutcome::Unreachable {
                detail: format!("连 {addr} 失败: {e}"),
            }
        }
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let mut req = format!("GET {path} HTTP/1.0\r\nHost: {host_port}\r\nConnection: close\r\n");
    if let Some(auth) = authorization {
        req.push_str(&format!("Authorization: {auth}\r\n"));
    }
    req.push_str("\r\n");
    if let Err(e) = stream.write_all(req.as_bytes()) {
        return ProbeOutcome::Unreachable {
            detail: format!("写请求失败: {e}"),
        };
    }
    let mut buf = [0u8; 512];
    let n = match stream.read(&mut buf) {
        Ok(n) => n,
        Err(e) => {
            return ProbeOutcome::Unreachable {
                detail: format!("读响应失败: {e}"),
            }
        }
    };
    let head = String::from_utf8_lossy(&buf[..n]).to_string();
    let Ok(line) = head.split("\r\n").next().map(str::to_string).ok_or(()) else {
        return ProbeOutcome::Unreachable {
            detail: "空响应".to_string(),
        };
    };
    match parse_status_line(&line) {
        Some(status) if (200..400).contains(&status) => ProbeOutcome::Healthy { status, line },
        Some(status) => ProbeOutcome::Unhealthy { status, line },
        None => ProbeOutcome::Unreachable {
            detail: format!("不是 HTTP 响应: {line:?}"),
        },
    }
}

/// `HTTP/1.1 200 OK` → `Some(200)`。
pub fn parse_status_line(line: &str) -> Option<u16> {
    let mut parts = line.split_whitespace();
    let proto = parts.next()?;
    if !proto.starts_with("HTTP/") {
        return None;
    }
    parts.next()?.parse::<u16>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn parses_normal_and_rejects_garbage() {
        assert_eq!(parse_status_line("HTTP/1.1 200 OK"), Some(200));
        assert_eq!(
            parse_status_line("HTTP/1.0 503 Service Unavailable"),
            Some(503)
        );
        assert_eq!(parse_status_line("garbage"), None);
        assert_eq!(parse_status_line("HTTP/1.1 abc OK"), None);
        assert_eq!(parse_status_line(""), None);
    }

    fn serve_once(status_line: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        thread::spawn(move || {
            if let Ok((mut conn, _)) = listener.accept() {
                let mut scratch = [0u8; 256];
                let _ = conn.read(&mut scratch);
                let _ = conn
                    .write_all(format!("{status_line}\r\nContent-Length: 0\r\n\r\n").as_bytes());
            }
        });
        addr.to_string()
    }

    #[test]
    fn healthy_and_unhealthy_are_distinguished() {
        let ok = serve_once("HTTP/1.1 200 OK");
        let out = http_probe(&ok, "/api/overview", None, Duration::from_secs(2));
        assert!(out.is_healthy(), "{out:?}");
        assert_eq!(out.status(), Some(200));

        let bad = serve_once("HTTP/1.1 503 Service Unavailable");
        let out = http_probe(&bad, "/api/overview", None, Duration::from_secs(2));
        assert!(!out.is_healthy(), "{out:?}");
        assert_eq!(out.status(), Some(503));
    }

    #[test]
    fn closed_port_is_unreachable_not_unhealthy() {
        // 关掉的端口必须是 Unreachable（"没人应答"），不能冒充 5xx——
        // 这两种情况在决策表里权重不同（前者可能是本机没起，后者是服务在报错）。
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        drop(listener);
        let out = http_probe(&addr, "/", None, Duration::from_millis(300));
        assert!(matches!(out, ProbeOutcome::Unreachable { .. }), "{out:?}");
        assert_eq!(out.status(), None);
    }

    #[test]
    fn https_is_refused_explicitly() {
        let out = http_probe(
            "https://127.0.0.1:443",
            "/",
            None,
            Duration::from_millis(200),
        );
        assert!(matches!(out, ProbeOutcome::Unreachable { .. }));
        assert!(out.detail().contains("https 未支持"));
    }
}
