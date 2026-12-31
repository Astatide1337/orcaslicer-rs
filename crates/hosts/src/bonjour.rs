//! Headless DNS-SD lookup from upstream `slic3r/Utils/Bonjour.cpp`.

use std::{
    collections::BTreeMap,
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, UdpSocket},
    time::{Duration, Instant},
};

use socket2::{Domain, Protocol, Socket, Type};

const IPV4_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const IPV6_GROUP: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xfb);
const PORT: u16 = 5353;
const PTR: u16 = 12;
const A: u16 = 1;
const AAAA: u16 = 28;
const MAX_PACKET: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BonjourReply {
    pub ip: IpAddr,
    pub port: u16,
    pub service_name: String,
    pub hostname: String,
    pub txt: BTreeMap<String, String>,
}

impl BonjourReply {
    pub fn full_address(&self) -> String {
        let scheme = if self.port == 443 { "https://" } else { "" };
        let port = if matches!(self.port, 80 | 443) { String::new() } else { format!(":{}", self.port) };
        let host = match self.ip {
            IpAddr::V4(ip) => ip.to_string(),
            IpAddr::V6(ip) => format!("[{ip}]"),
        };
        let path = self.txt.get("path").map_or("/", String::as_str);
        let path = if path == "/" { "" } else { path };
        format!("{scheme}{host}{port}{path}")
    }
}

pub struct Bonjour {
    pub service: String,
    pub protocol: String,
    pub txt_keys: Vec<String>,
    pub timeout: Duration,
    pub retries: u32,
}

impl Bonjour {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            protocol: "tcp".into(),
            txt_keys: Vec::new(),
            timeout: Duration::from_secs(10),
            retries: 1,
        }
    }

    pub(crate) fn target_v4() -> SocketAddr {
        SocketAddr::from((IPV4_GROUP, PORT))
    }

    pub fn interface_v4(address: Ipv4Addr) -> io::Result<(UdpSocket, SocketAddr)> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT)).into())?;
        socket.join_multicast_v4(&IPV4_GROUP, &address)?;
        socket.set_multicast_if_v4(&address)?;
        Ok((socket.into(), SocketAddr::from((IPV4_GROUP, PORT))))
    }

    pub fn interface_v6(index: u32) -> io::Result<(UdpSocket, SocketAddr)> {
        let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_only_v6(true)?;
        socket.set_reuse_address(true)?;
        socket.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, PORT)).into())?;
        socket.join_multicast_v6(&IPV6_GROUP, index)?;
        socket.set_multicast_if_v6(index)?;
        Ok((socket.into(), SocketAddrV6::new(IPV6_GROUP, PORT, 0, index).into()))
    }

    pub fn lookup(&self, socket: &UdpSocket, destination: SocketAddr) -> io::Result<Vec<BonjourReply>> {
        let service = self.service_domain()?;
        let query = request(&[&format!("_{}", self.service), &format!("_{}", self.protocol), "local"], PTR);
        let mut replies = Vec::new();
        self.exchange(socket, destination, &[query], |packet, remote| {
            if let Some(message) = Message::parse(packet, &self.txt_keys) {
                let ip = message.address().map_or(remote, |(ip, _)| ip);
                for (name, mut record) in message.services {
                    let Some(service_name) = name.strip_suffix(&service) else { continue };
                    let Some((port, hostname)) = record.srv else { continue };
                    let path = record.txt.entry("path".into()).or_insert_with(|| "/".into());
                    if !path.starts_with('/') {
                        path.insert(0, '/');
                    }
                    if !service_name.is_empty() {
                        replies.push(BonjourReply {
                            ip,
                            port,
                            service_name: service_name.into(),
                            hostname,
                            txt: record.txt,
                        });
                    }
                }
            }
            false
        })?;
        Ok(replies)
    }

    pub fn resolve(&self, socket: &UdpSocket, destination: SocketAddr, host: &str) -> io::Result<Vec<IpAddr>> {
        let label = host.strip_suffix(".local").ok_or_else(|| invalid("Expected a .local hostname"))?;
        if label.len() > 30 || label.is_empty() || label.contains('.') {
            return Err(invalid("Invalid Bonjour hostname"));
        }
        let queries = [request(&[label, "local"], A), request(&[label, "local"], AAAA)];
        let mut addresses = Vec::new();
        self.exchange(socket, destination, &queries, |packet, _| {
            if let Some(message) = Message::parse(packet, &[])
                && let Some((ip, name)) = message.address()
                && name.eq_ignore_ascii_case(host)
                && !addresses.contains(&ip)
            {
                addresses.push(ip);
            }
            !addresses.is_empty()
        })?;
        Ok(addresses)
    }

    fn service_domain(&self) -> io::Result<String> {
        if self.service.len() > 15 || self.protocol.len() > 15 {
            return Err(invalid("Bonjour service and protocol are limited to 15 bytes"));
        }
        Ok(format!("._{}._{}.local", self.service, self.protocol))
    }

    fn exchange(
        &self,
        socket: &UdpSocket,
        destination: SocketAddr,
        queries: &[Vec<u8>],
        mut packet: impl FnMut(&[u8], IpAddr) -> bool,
    ) -> io::Result<()> {
        let previous = socket.read_timeout()?;
        let result = (|| {
            let mut buffer = [0; MAX_PACKET + 1];
            for _ in 0..self.retries {
                let deadline =
                    Instant::now().checked_add(self.timeout).ok_or_else(|| invalid("Bonjour timeout is too long"))?;
                for query in queries {
                    socket.send_to(query, destination)?;
                }
                let mut stop = false;
                while let Some(remaining) = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
                    socket.set_read_timeout(Some(remaining))?;
                    match socket.recv_from(&mut buffer) {
                        Ok((size, source)) => stop |= packet(&buffer[..size], source.ip()),
                        Err(err) if matches!(err.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => break,
                        Err(err) => return Err(err),
                    }
                }
                if stop {
                    break;
                }
            }
            Ok(())
        })();
        result.and(socket.set_read_timeout(previous))
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn request(labels: &[&str], kind: u16) -> Vec<u8> {
    let mut result = vec![0; 12];
    result[5] = 1;
    for label in labels {
        result.push(label.len() as u8);
        result.extend_from_slice(label.as_bytes());
    }
    result.push(0);
    result.extend_from_slice(&kind.to_be_bytes());
    result.extend([0, 255]);
    result
}

#[derive(Default)]
struct Service {
    srv: Option<(u16, String)>,
    txt: BTreeMap<String, String>,
}

#[derive(Default)]
struct Message {
    v4: Option<(IpAddr, String)>,
    v6: Option<(IpAddr, String)>,
    services: BTreeMap<String, Service>,
}

impl Message {
    fn address(&self) -> Option<(IpAddr, &str)> {
        self.v4.as_ref().or(self.v6.as_ref()).map(|(address, name)| (*address, name.as_str()))
    }

    fn parse(packet: &[u8], keys: &[String]) -> Option<Self> {
        if !(17..=MAX_PACKET).contains(&packet.len()) {
            return None;
        }
        let questions = u16_at(packet, 4)?;
        let answers = u16_at(packet, 6)?;
        if questions > 1 || answers > 30 {
            return None;
        }
        let records = u32::from(answers) + u32::from(u16_at(packet, 8)?) + u32::from(u16_at(packet, 10)?);
        let mut offset = 12;
        if questions == 1 {
            name(packet, &mut offset, 0)?;
            packet.get(offset..offset + 4)?;
            offset += 4;
        }
        let mut result = Self::default();
        for _ in 0..records {
            let record_name = name(packet, &mut offset, 0)?;
            let kind = u16_at(packet, offset)?;
            let length = usize::from(u16_at(packet, offset + 8)?);
            offset += 10;
            let end = offset + length;
            let bytes = packet.get(offset..end)?;
            match kind {
                A => {
                    let ip = Ipv4Addr::from(<[u8; 4]>::try_from(bytes).ok()?);
                    result.v4 = Some((ip.into(), record_name));
                }
                AAAA => {
                    let ip = Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?);
                    result.v6 = Some((ip.into(), record_name));
                }
                33 if length >= 8 => {
                    let mut target = offset + 6;
                    if let Some(hostname) = name(packet, &mut target, 0)
                        && target <= end
                    {
                        result.services.entry(record_name).or_default().srv = Some((u16_at(bytes, 4)?, hostname));
                    }
                }
                16 => {
                    if let Some(txt) = txt(bytes, keys) {
                        result.services.entry(record_name).or_default().txt = txt;
                    }
                }
                _ => {}
            }
            offset = end;
        }
        Some(result)
    }
}

/// The question which services there are.
pub(crate) fn service_query() -> Vec<u8> {
    request(&["_services", "_dns-sd", "_udp", "local"], PTR)
}

/// The names of the services in an answer to `service_query`.
pub(crate) fn answers_to_services(packet: &[u8]) -> Option<Vec<String>> {
    let (questions, answers) = (u16_at(packet, 4)?, u16_at(packet, 6)?);
    let ours = |name: &str| name.eq_ignore_ascii_case("_services._dns-sd._udp.local");
    let mut offset = 12;
    for _ in 0..questions {
        if !ours(&name(packet, &mut offset, 0)?) {
            return None;
        }
        offset += 4;
    }
    let mut found = Vec::new();
    for _ in 0..answers {
        let own = ours(&name(packet, &mut offset, 0)?);
        let (kind, length) = (u16_at(packet, offset)?, u16_at(packet, offset + 8)?);
        offset += 10;
        if own && kind == PTR {
            found.push(name(packet, &mut offset.clone(), 0)?);
        }
        offset += usize::from(length);
    }
    Some(found)
}

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(offset..offset + 2)?.try_into().ok()?))
}

fn name(packet: &[u8], offset: &mut usize, depth: u8) -> Option<String> {
    if depth >= 10 {
        return None;
    }
    let mut parts = Vec::new();
    loop {
        let prefix = *packet.get(*offset)?;
        *offset += 1;
        match prefix {
            0 => break,
            1..=63 => {
                let end = *offset + usize::from(prefix);
                let label = packet.get(*offset..end)?;
                if !label.iter().all(|byte| (0x20..=0x7f).contains(byte)) {
                    return None;
                }
                parts.push(std::str::from_utf8(label).ok()?.to_string());
                *offset = end;
            }
            192..=255 => {
                let mut target = usize::from(prefix & 0x3f) << 8 | usize::from(*packet.get(*offset)?);
                *offset += 1;
                parts.push(name(packet, &mut target, depth + 1)?);
                break;
            }
            _ => return None,
        }
    }
    let result = parts.join(".");
    (!result.is_empty() && result.len() <= 253).then_some(result)
}

fn txt(mut data: &[u8], keys: &[String]) -> Option<BTreeMap<String, String>> {
    let mut items = BTreeMap::new();
    while let Some((&length, rest)) = data.split_first() {
        if length == 0 {
            return None;
        }
        let (entry, remaining) = rest.split_at_checked(usize::from(length))?;
        if let Ok(entry) = std::str::from_utf8(entry)
            && let Some((key, value)) = entry.split_once('=')
            && !value.is_empty()
            && (key == "path" || keys.iter().any(|name| name == key))
        {
            items.entry(key.to_string()).or_insert_with(|| value.to_string());
        }
        data = remaining;
    }
    Some(items)
}
