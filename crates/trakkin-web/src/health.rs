use std::{
    future::Future,
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

use axum::{Router, extract::State, http::StatusCode, routing::get};
use tokio::time::timeout;

pub const LIVE_PATH: &str = "/livez";
pub const READY_PATH: &str = "/readyz";
const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(3);
/// Shorter than the health check, so a slow check is reported instead of timing out.
const READY_TIMEOUT: Duration = Duration::from_secs(2);

/// Answers whether the process runs, and whether `is_ready` says that it can serve requests.
pub fn health_routes<S, F>(is_ready: impl Fn(S) -> F + Clone + Send + Sync + 'static) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    F: Future<Output = bool> + Send + 'static,
{
    let ready = move |State(state): State<S>| {
        let check = timeout(READY_TIMEOUT, is_ready(state));
        async move {
            match check.await {
                Ok(true) => StatusCode::OK,
                _ => StatusCode::SERVICE_UNAVAILABLE,
            }
        }
    };
    Router::new()
        .route(LIVE_PATH, get(async || StatusCode::OK))
        .route(READY_PATH, get(ready))
}

pub fn healthcheck(bind: impl ToSocketAddrs) -> io::Result<()> {
    let deadline = Instant::now() + HEALTHCHECK_TIMEOUT;
    let mut stream = connect(bind, deadline)?;
    stream.set_write_timeout(Some(deadline.saturating_duration_since(Instant::now())))?;
    write!(
        stream,
        "GET {READY_PATH} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )?;
    read_status(&mut stream, deadline)
}

fn connect(bind: impl ToSocketAddrs, deadline: Instant) -> io::Result<TcpStream> {
    let mut error = io::Error::other("web bind address did not resolve");
    for address in bind.to_socket_addrs()?.map(healthcheck_address) {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(io::ErrorKind::TimedOut)?;
        match TcpStream::connect_timeout(&address, remaining) {
            Ok(stream) => return Ok(stream),
            Err(cause) => error = cause,
        }
    }
    Err(error)
}

fn read_status(stream: &mut TcpStream, deadline: Instant) -> io::Result<()> {
    let mut line = [0; 1024];
    let mut used = 0;
    while used < line.len() {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(io::ErrorKind::TimedOut)?;
        stream.set_read_timeout(Some(remaining))?;
        let count = stream.read(&mut line[used..])?;
        if count == 0 {
            break;
        }
        used += count;
        if let Some(end) = line[..used].iter().position(|&byte| byte == b'\n') {
            if line[..end].ends_with(b"\r") && healthy_http_status(&line[..end]) {
                return Ok(());
            }
            break;
        }
    }
    Err(io::Error::other("invalid or unsuccessful HTTP status line"))
}

fn healthcheck_address(bind: SocketAddr) -> SocketAddr {
    let address = match bind.ip() {
        IpAddr::V4(address) if address.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(address) if address.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        address => address,
    };
    SocketAddr::new(address, bind.port())
}

fn healthy_http_status(response: &[u8]) -> bool {
    response.starts_with(b"HTTP/1.1 200 ") || response.starts_with(b"HTTP/1.0 200 ")
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn only_a_ready_process_reports_that_it_is_ready() {
        let router = health_routes(async |delay: Duration| {
            tokio::time::sleep(delay).await;
            delay.is_zero() || delay > READY_TIMEOUT
        });
        for (path, delay, status) in [
            (LIVE_PATH, READY_TIMEOUT * 2, StatusCode::OK),
            (READY_PATH, Duration::ZERO, StatusCode::OK),
            (
                READY_PATH,
                READY_TIMEOUT / 2,
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            (
                READY_PATH,
                READY_TIMEOUT * 2,
                StatusCode::SERVICE_UNAVAILABLE,
            ),
        ] {
            let request = Request::get(path).body(Body::empty()).unwrap();
            let router = router.clone().with_state(delay);
            let response = router.oneshot(request).await.unwrap();
            assert_eq!(response.status(), status, "{path} {delay:?}");
        }
    }

    #[test]
    fn healthcheck_resolves_hostnames_and_reads_fragmented_status_lines() {
        let listener = TcpListener::bind("localhost:0").unwrap();
        let bind = format!("localhost:{}", listener.local_addr().unwrap().port());
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut client = connect(&bind, deadline).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        server.write_all(b"HTTP/1.1 2").unwrap();
        server.write_all(b"00 OK\r\n").unwrap();
        read_status(&mut client, deadline).unwrap();
    }

    #[test]
    fn healthcheck_uses_loopback_for_unspecified_bind_addresses() {
        assert_eq!(
            healthcheck_address("0.0.0.0:8888".parse().unwrap()),
            "127.0.0.1:8888".parse().unwrap()
        );
        assert_eq!(
            healthcheck_address("[::]:8888".parse().unwrap()),
            "[::1]:8888".parse().unwrap()
        );
    }

    #[test]
    fn healthcheck_reads_a_complete_bounded_status_line() {
        for (status, success) in [
            ("HTTP/1.1 200 OK\r\n", true),
            ("HTTP/1.0 200 OK\r\n", true),
            ("HTTP/1.1 503 Busy\r\n", false),
            ("HTTP/1.1 200 OK", false),
            (&"x".repeat(1024), false),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut server, _) = listener.accept().unwrap();
            server.write_all(status.as_bytes()).unwrap();
            drop(server);
            assert_eq!(
                read_status(&mut client, Instant::now() + Duration::from_secs(1)).is_ok(),
                success
            );
        }
    }
}
