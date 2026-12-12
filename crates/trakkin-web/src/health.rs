use std::{
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

pub const LIVE_PATH: &str = "/livez";
pub const READY_PATH: &str = "/readyz";

pub fn healthcheck(bind: impl ToSocketAddrs) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(3);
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
    use super::*;

    #[test]
    fn healthcheck_resolves_hostnames_and_reads_fragmented_status_lines() {
        let listener = std::net::TcpListener::bind("localhost:0").unwrap();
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
            healthcheck_address("0.0.0.0:8888".parse().expect("IPv4 bind address")),
            "127.0.0.1:8888".parse().expect("IPv4 health address")
        );
        assert_eq!(
            healthcheck_address("[::]:8888".parse().expect("IPv6 bind address")),
            "[::1]:8888".parse().expect("IPv6 health address")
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
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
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
