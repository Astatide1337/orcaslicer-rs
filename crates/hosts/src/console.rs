//! Upstream `slic3r/Utils/TCPConsole.cpp` command and response framing.

use std::{
    io::{self, BufRead, BufReader, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

use crate::{HostError, Result};

pub enum ConsoleMessage<'a> {
    Command(&'a str),
    Data(&'a [u8]),
}

pub struct TcpConsole<'a> {
    pub host: &'a str,
    pub port: u16,
}

impl TcpConsole<'_> {
    pub fn run(&self, messages: &[ConsoleMessage<'_>]) -> Result<()> {
        let endpoint = (self.host, self.port)
            .to_socket_addrs()
            .ok()
            .and_then(|mut addresses| addresses.next())
            .ok_or_else(|| crate::http::error("Success"))?;
        let stream = TcpStream::connect_timeout(&endpoint, Duration::from_secs(5)).map_err(console_error)?;
        let timeout = Some(Duration::from_secs(10));
        stream.set_read_timeout(timeout).map_err(console_error)?;
        stream.set_write_timeout(timeout).map_err(console_error)?;
        let mut connection = BufReader::new(stream);
        for message in messages {
            match message {
                ConsoleMessage::Data(data) => connection.get_mut().write_all(data).map_err(console_error)?,
                ConsoleMessage::Command(command) => {
                    let mut outgoing = command.as_bytes().to_vec();
                    outgoing.push(b'\n');
                    connection.get_mut().write_all(&outgoing).map_err(console_error)?;
                    wait_for_ok(&mut connection)?;
                }
            }
        }
        Ok(())
    }
}

fn wait_for_ok(reader: &mut impl BufRead) -> Result<()> {
    let mut line = Vec::new();
    let mut overlong = false;
    loop {
        let bytes = reader.fill_buf().map_err(console_error)?;
        if bytes.is_empty() {
            return Err(crate::http::error("End of file"));
        }
        let newline = bytes.iter().position(|&byte| byte == b'\n');
        let size = newline.map_or(bytes.len(), |index| index + 1);
        if !overlong && line.len() + size < 1024 {
            line.extend_from_slice(&bytes[..size]);
        } else {
            overlong = true;
        }
        reader.consume(size);
        if newline.is_some() {
            if !overlong && line.trim_ascii().eq_ignore_ascii_case(b"ok") {
                return Ok(());
            }
            line.clear();
            overlong = false;
        }
    }
}

fn console_error(error: io::Error) -> HostError {
    let text = match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "Connection timed out",
        io::ErrorKind::ConnectionRefused => "Connection refused",
        io::ErrorKind::ConnectionReset => "Connection reset by peer",
        io::ErrorKind::UnexpectedEof => "End of file",
        _ => return crate::http::error(error.to_string()),
    };
    crate::http::error(text)
}
