//! MQTT 3.1.1 subset used by a LAN printer. Clean sessions and QoS 0/1 only.
use super::{Config, tls};
use std::{
    io::{self, Read, Write},
    time::Instant,
};

const MAX_PACKET: usize = 1024 * 1024;
const KEEPALIVE: u16 = 15;
pub(super) const BAD_CODE: &str = "Printer rejected the access code. Check the LAN access code on its screen.";

pub(super) struct Broker {
    stream: tls::Stream,
    pending: Vec<u8>,
    id: u16,
    pub last_write: Instant,
    pub report: String,
    request: String,
}

impl Broker {
    pub fn connect(config: &Config) -> Result<Self, String> {
        let addr = (config.ip, config.ports.mqtt).into();
        let pin = config.pin();
        // Start fresh on each reconnect so every MQTT connection checks the current leaf.
        let stream = tls::open(addr, &config.serial, tls::config(pin.clone()))?;
        let mut mqtt = Self {
            stream,
            pending: Vec::new(),
            id: 0,
            last_write: Instant::now(),
            report: format!("device/{}/report", config.serial),
            request: format!("device/{}/request", config.serial),
        };
        let mut login = b"\0\x04MQTT\x04\xc2".to_vec();
        login.extend(KEEPALIVE.to_be_bytes());
        field(&mut login, &format!("orca-{}", std::process::id()))?;
        field(&mut login, "bblp")?;
        field(&mut login, &config.code)?;
        mqtt.write(0x10, &login).map_err(|_| tls::offline(addr))?;
        match mqtt.read().map_err(|_| tls::offline(addr))? {
            Some((0x20, body)) if body == [0, 0] => tls::keep(&mqtt.stream, &pin)?,
            Some((0x20, body)) if matches!(body.as_slice(), [0, 4 | 5]) => {
                return Err(BAD_CODE.into());
            }
            _ => return Err("Printer did not accept the MQTT connection.".into()),
        }
        let id = mqtt.next_id();
        let mut subscribe = id.to_be_bytes().to_vec();
        field(&mut subscribe, &mqtt.report)?;
        subscribe.push(1);
        mqtt.write(0x82, &subscribe).map_err(|_| tls::offline(addr))?;
        match mqtt.read().map_err(|_| tls::offline(addr))? {
            Some((0x90, body)) if body.len() == 3 && body[..2] == id.to_be_bytes() && body[2] <= 1 => {}
            _ => return Err("Printer refused the status subscription.".into()),
        }
        mqtt.stream
            .sock
            .set_read_timeout(Some(std::time::Duration::from_millis(150)))
            .map_err(|_| tls::offline(addr))?;
        Ok(mqtt)
    }

    fn next_id(&mut self) -> u16 {
        self.id = self.id.wrapping_add(1).max(1);
        self.id
    }

    fn write(&mut self, header: u8, body: &[u8]) -> io::Result<()> {
        let mut packet = vec![header];
        let mut len = body.len();
        loop {
            let digit = (len % 128) as u8;
            len /= 128;
            packet.push(digit | if len == 0 { 0 } else { 0x80 });
            if len == 0 {
                break;
            }
        }
        packet.extend_from_slice(body);
        self.stream.write_all(&packet)?;
        self.stream.flush()?;
        self.last_write = Instant::now();
        Ok(())
    }

    pub fn read(&mut self) -> io::Result<Option<(u8, Vec<u8>)>> {
        loop {
            if let Some((header, start, end)) = frame(&self.pending)? {
                let body = self.pending[start..end].to_vec();
                self.pending.drain(..end);
                return Ok(Some((header, body)));
            }
            let mut bytes = [0; 8192];
            match self.stream.read(&mut bytes) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(len) => self.pending.extend_from_slice(&bytes[..len]),
                Err(error) if super::timed_out(&error) => return Ok(None),
                Err(error) => return Err(error),
            }
        }
    }

    pub fn publish(&mut self, json: &str, qos: bool) -> io::Result<()> {
        let mut body = Vec::new();
        field(&mut body, &self.request).map_err(|_| invalid())?;
        if qos {
            body.extend(self.next_id().to_be_bytes());
        }
        body.extend_from_slice(json.as_bytes());
        self.write(if qos { 0x32 } else { 0x30 }, &body)
    }

    pub fn report(&mut self, header: u8, body: &[u8]) -> io::Result<Option<String>> {
        let len = u16::from_be_bytes(body.get(..2).ok_or_else(invalid)?.try_into().map_err(|_| invalid())?) as usize;
        let topic = body.get(2..2 + len).ok_or_else(invalid)?;
        let mut payload = &body[2 + len..];
        match (header >> 1) & 3 {
            0 => {}
            1 => {
                self.write(0x40, payload.get(..2).ok_or_else(invalid)?)?;
                payload = &payload[2..];
            }
            _ => return Err(invalid()),
        }
        Ok((topic == self.report.as_bytes()).then(|| String::from_utf8_lossy(payload).into_owned()))
    }

    pub fn ping(&mut self) -> io::Result<()> {
        self.write(0xc0, &[])
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid MQTT packet")
}

fn field(body: &mut Vec<u8>, text: &str) -> Result<(), String> {
    let len = u16::try_from(text.len()).map_err(|_| "MQTT field is too long.")?;
    body.extend(len.to_be_bytes());
    body.extend_from_slice(text.as_bytes());
    Ok(())
}

fn frame(bytes: &[u8]) -> io::Result<Option<(u8, usize, usize)>> {
    let mut len = 0;
    for i in 1..=4 {
        let Some(&digit) = bytes.get(i) else { return Ok(None) };
        len |= usize::from(digit & 127) << ((i - 1) * 7);
        if len > MAX_PACKET {
            return Err(invalid());
        }
        if digit < 128 {
            let end = i + 1 + len;
            return Ok((bytes.len() >= end).then(|| (bytes[0], i + 1, end)));
        }
    }
    Err(invalid())
}
