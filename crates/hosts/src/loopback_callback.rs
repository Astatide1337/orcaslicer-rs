//! Small bounded HTTP listener shared by browser authorization flows.

use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

use crate::{HostError, Result, http};

pub struct LoopbackCallback(TcpListener);

impl LoopbackCallback {
    pub fn bind(port: u16) -> Result<Self> {
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|error| http::error(error.to_string()))?;
        listener.set_nonblocking(true).map_err(|error| http::error(error.to_string()))?;
        Ok(Self(listener))
    }

    pub fn port(&self) -> Result<u16> {
        self.0.local_addr().map(|addr| addr.port()).map_err(|error| http::error(error.to_string()))
    }

    pub fn wait(
        self,
        path: &str,
        timeout: Duration,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<(TcpStream, url::Url)> {
        let start = Instant::now();
        while let Some(left) = timeout.checked_sub(start.elapsed()).filter(|left| !left.is_zero()) {
            if cancelled() {
                return Err(HostError::Cancelled);
            }
            match self.0.accept() {
                Ok((mut stream, _)) => match callback_target(&mut stream, left) {
                    Ok(target) if target.path() == path => return Ok((stream, target)),
                    Ok(_) => {
                        let _ = stream
                            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                    Err(_) => {
                        let _ = stream
                            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                },
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(left.min(Duration::from_millis(25)));
                }
                Err(error) => return Err(http::error(error.to_string())),
            }
        }
        Err(http::error("OAuth callback timed out"))
    }
}

fn callback_target(stream: &mut TcpStream, timeout: Duration) -> Result<url::Url> {
    let parse_error = || http::error("Invalid OAuth callback request");
    let timeout = timeout.min(Duration::from_secs(1));
    let start = Instant::now();
    stream.set_write_timeout(Some(timeout)).map_err(|_| parse_error())?;
    let mut buffer = [0; 8192];
    let mut filled = 0;
    let request = loop {
        let remaining = timeout.checked_sub(start.elapsed()).filter(|left| !left.is_zero()).ok_or_else(parse_error)?;
        stream.set_read_timeout(Some(remaining)).map_err(|_| parse_error())?;
        let read = stream.read(&mut buffer[filled..]).map_err(|_| parse_error())?;
        if read == 0 {
            return Err(parse_error());
        }
        filled += read;
        if let Some(end) = buffer[..filled].windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            let header = std::str::from_utf8(&buffer[..end]).map_err(|_| parse_error())?;
            break header.lines().next().unwrap_or_default();
        }
    };
    let mut fields = request.split_ascii_whitespace();
    match (fields.next(), fields.next(), fields.next(), fields.next()) {
        (Some("GET"), Some(target), Some("HTTP/1.0" | "HTTP/1.1"), None)
            if target.starts_with('/') && !target.starts_with("//") =>
        {
            url::Url::parse(&format!("http://localhost{target}")).map_err(|_| parse_error())
        }
        _ => Err(parse_error()),
    }
}
