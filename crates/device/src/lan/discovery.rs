//! Passive discovery. Only the UDP sender's address is used for pairing.
use crate::Discovery;
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    sync::mpsc::{self, Receiver},
    time::Duration,
};

pub const PORTS: [u16; 2] = [2021, 1990];
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);

pub fn announcement(packet: &[u8], peer: IpAddr) -> Option<Discovery> {
    let mut lines = std::str::from_utf8(packet).ok()?.lines();
    let first = lines.next()?;
    if !first.eq_ignore_ascii_case("NOTIFY * HTTP/1.1") && !first.starts_with("HTTP/1.1 200") {
        return None;
    }
    let headers: Vec<_> = lines.take_while(|l| !l.is_empty()).filter_map(|l| l.split_once(':')).collect();
    let get = |key: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map_or("", |(_, v)| v.trim());
    if get("NTS").eq_ignore_ascii_case("ssdp:byebye") {
        return None;
    }
    let name = get("DevName.bambu.com");
    let model = get("DevModel.bambu.com");
    let connection = get("DevConnect.bambu.com");
    let usn = get("USN").split("::").next()?;
    let serial = usn.strip_prefix("uuid:").unwrap_or(usn);
    if !super::valid_serial(serial) || name.is_empty() || model.is_empty() {
        return None;
    }
    Some(Discovery {
        dev_name: name.into(),
        dev_id: serial.into(),
        dev_ip: peer.to_string(),
        dev_type: model.into(),
        dev_signal: get("DevSignal.bambu.com").into(),
        connect_type: connection.into(),
        bind_state: get("DevBind.bambu.com").into(),
        sec_link: get("DevSecLink.bambu.com").into(),
        ssdp_version: get("DevVersion.bambu.com").into(),
        connection_name: String::new(),
    })
}

fn bind(address: Ipv4Addr, port: u16) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.bind(&SocketAddr::from((address, port)).into())?;
    let socket = UdpSocket::from(socket);
    if address.is_unspecified() {
        // Still receive broadcast and unicast notifications when the machine
        // has no multicast route (for example a direct Ethernet connection).
        let _ = socket.join_multicast_v4(&GROUP, &address);
    }
    socket.set_read_timeout(Some(Duration::from_millis(250)))?;
    Ok(socket)
}

/// Use an unspecified address for multicast and unicast, or bind one local interface for unicast.
pub struct DiscoveryListener {
    pub reports: Receiver<Result<Discovery, String>>,
    _live: std::sync::Arc<()>,
}

pub fn discover(address: Ipv4Addr, ports: [u16; 2]) -> DiscoveryListener {
    let (tx, rx) = mpsc::sync_channel(64);
    let live = std::sync::Arc::new(());
    for port in ports {
        let tx = tx.clone();
        let live = std::sync::Arc::downgrade(&live);
        std::thread::spawn(move || {
            let socket = match bind(address, port) {
                Ok(socket) => socket,
                Err(_) => {
                    let _ = tx.try_send(Err(format!("Could not listen for Bambu printers on UDP port {port}.")));
                    return;
                }
            };
            let mut packet = [0; 8192];
            loop {
                if live.strong_count() == 0 {
                    break;
                }
                match socket.recv_from(&mut packet) {
                    Ok((len, peer)) => {
                        if let Some(printer) = announcement(&packet[..len], peer.ip())
                            && matches!(tx.try_send(Ok(printer)), Err(mpsc::TrySendError::Disconnected(_)))
                        {
                            break;
                        }
                    }
                    Err(error) if super::timed_out(&error) => {}
                    Err(_) => break,
                }
            }
        });
    }
    DiscoveryListener { reports: rx, _live: live }
}
