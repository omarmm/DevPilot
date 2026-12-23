//! Minimal HTTP/1.0 GET restricted to the loopback interface (local worker health checks).
//! Deliberately not a general HTTP client: the host is fixed to 127.0.0.1.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

pub fn get(port: u16, path: &str, timeout: Duration) -> Option<(u16, String)> {
    request(port, "GET", path, None, timeout, 64 * 1024)
}

/// JSON POST to the loopback interface (for example a local model server's metadata API).
pub fn post_json(port: u16, path: &str, body: &str, timeout: Duration) -> Option<(u16, String)> {
    request(port, "POST", path, Some(body), timeout, 512 * 1024)
}

fn request(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
    timeout: Duration,
    limit: u64,
) -> Option<(u16, String)> {
    if !path.starts_with('/') || path.contains(['\r', '\n', ' ']) {
        return None;
    }
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    let payload = body.unwrap_or_default();
    let mut head = format!(
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1\r\nAccept: application/json\r\nConnection: close\r\n"
    );
    if body.is_some() {
        head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            payload.len()
        ));
    }
    head.push_str("\r\n");
    head.push_str(payload);
    stream.write_all(head.as_bytes()).ok()?;
    let mut buf = Vec::new();
    stream.take(limit).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let status = head
        .lines()
        .next()?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some((status, body.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn reads_status_and_body_from_a_local_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut req = [0u8; 512];
            let _ = s.read(&mut req);
            s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"status\":\"ok\"}",
            )
            .unwrap();
        });
        let (status, body) = get(port, "/api/health", Duration::from_secs(2)).unwrap();
        assert_eq!(status, 200);
        assert_eq!(body, "{\"status\":\"ok\"}");
    }

    #[test]
    fn rejects_request_smuggling_and_closed_ports() {
        assert!(get(1, "/x\r\nHost: evil", Duration::from_millis(100)).is_none());
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port(); // dropped → closed
        assert!(get(port, "/api/health", Duration::from_millis(200)).is_none());
    }
}
