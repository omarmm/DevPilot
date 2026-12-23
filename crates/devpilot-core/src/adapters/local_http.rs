//! Minimal HTTP/1.0 GET restricted to the loopback interface (local worker health checks).
//! Deliberately not a general HTTP client: the host is fixed to 127.0.0.1.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// Why a loopback request produced no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Nothing accepted the connection, or the request itself was refused as malformed.
    Unreachable,
    /// The connection stayed open but no complete answer arrived in time.
    TimedOut,
    /// The server went away before it sent a complete answer.
    Closed,
}

pub fn get(port: u16, path: &str, timeout: Duration) -> Option<(u16, String)> {
    request(port, "GET", path, None, timeout, 64 * 1024).ok()
}

/// JSON POST to the loopback interface (for example a local model server's metadata API).
pub fn post_json(port: u16, path: &str, body: &str, timeout: Duration) -> Option<(u16, String)> {
    try_post_json(port, path, body, timeout).ok()
}

/// Like [`post_json`], but says why there was no answer.
pub fn try_post_json(
    port: u16,
    path: &str,
    body: &str,
    timeout: Duration,
) -> Result<(u16, String), Failure> {
    request(port, "POST", path, Some(body), timeout, 512 * 1024)
}

fn io_failure(err: std::io::Error) -> Failure {
    match err.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => Failure::TimedOut,
        _ => Failure::Closed,
    }
}

fn request(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
    timeout: Duration,
    limit: u64,
) -> Result<(u16, String), Failure> {
    if !path.starts_with('/') || path.contains(['\r', '\n', ' ']) {
        return Err(Failure::Unreachable);
    }
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, timeout).map_err(|_| Failure::Unreachable)?;
    stream.set_read_timeout(Some(timeout)).map_err(io_failure)?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(io_failure)?;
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
    stream.write_all(head.as_bytes()).map_err(io_failure)?;
    let mut buf = Vec::new();
    stream
        .take(limit)
        .read_to_end(&mut buf)
        .map_err(io_failure)?;
    let text = String::from_utf8_lossy(&buf);
    let (head, body) = text.split_once("\r\n\r\n").ok_or(Failure::Closed)?;
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        .ok_or(Failure::Closed)?;
    Ok((status, body.to_string()))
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
    fn tells_a_closed_connection_from_a_timeout_and_a_missing_server() {
        let post = |port, ms| try_post_json(port, "/api/chat", "{}", Duration::from_millis(ms));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            // First client: read the request, then go away without answering.
            let (mut s, _) = listener.accept().unwrap();
            let _ = s.read(&mut [0u8; 1024]);
            drop(s);
            // Second client: keep the connection open but stay silent.
            let (s, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_millis(600));
            drop(s);
        });
        assert_eq!(post(port, 5000), Err(Failure::Closed));
        assert_eq!(post(port, 150), Err(Failure::TimedOut));
        server.join().unwrap();
        // Port 1 has no listener; a just-freed port could be taken by a parallel test.
        assert_eq!(post(1, 500), Err(Failure::Unreachable));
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
