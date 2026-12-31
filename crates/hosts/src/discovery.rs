//! Printers that announce themselves: `BonjourDialog`, `CrealityHostDiscovery.cpp` and `Flashforge::discover_printers`.

use std::{
    collections::BTreeSet,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    time::Duration,
};

use serde_json::Value;

use crate::{
    Connection, FlashforgeDiscoveredPrinter, FlashforgeDiscovery, Result,
    bonjour::{Bonjour, BonjourReply, answers_to_services, service_query},
    creality::model_name,
    http,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrealityHost {
    pub ip: String,
    pub hostname: String,
    pub model: String,
}

/// The addresses of this computer, without the loopback one.
fn interfaces() -> Vec<Ipv4Addr> {
    let found = if_addrs::get_if_addrs().unwrap_or_default();
    let addresses = found.iter().filter(|i| !i.is_loopback()).map(if_addrs::Interface::ip);
    addresses.filter_map(|ip| if let IpAddr::V4(ip) = ip { Some(ip) } else { None }).collect()
}

/// Asks every network for printers with OctoPrint or a service like it, three times. `found` gets all printers known
/// after each time and whether that is the end, and returns whether to go on.
pub fn octoprint(found: &mut dyn FnMut(&[BonjourReply], bool) -> bool) {
    let mut search = Bonjour::new("octoprint");
    search.txt_keys = vec!["version".into(), "model".into()];
    (search.retries, search.timeout) = (1, Duration::from_secs(4));
    let search = &search;
    let mut known: Vec<BonjourReply> = Vec::new();
    for last in [false, false, true] {
        known.extend(std::thread::scope(|scope| {
            let start = |ip| {
                scope.spawn(move || {
                    let (socket, target) = Bonjour::interface_v4(ip)?;
                    search.lookup(&socket, target)
                })
            };
            let searches: Vec<_> = interfaces().into_iter().map(start).collect();
            searches.into_iter().filter_map(|s| s.join().ok()?.ok()).flatten().collect::<Vec<_>>()
        }));
        known.sort_by_key(BonjourReply::full_address);
        known.dedup_by_key(|r| r.full_address());
        // These print with resin.
        known.retain(|r| r.txt.get("model").is_none_or(|m| m != "SL1"));
        if !found(&known, last) {
            return;
        }
    }
}

/// "K2-DB19" for "_Creality-543324280CDB19._udp.local".
fn hostname(service: &str) -> String {
    let Some((_, rest)) = service.rsplit_once('-') else { return String::new() };
    let Some((suffix, _)) = rest.split_once('.') else { return String::new() };
    let start = suffix.char_indices().rev().nth(3).map_or(0, |(i, _)| i);
    if suffix.is_empty() { String::new() } else { format!("K2-{}", &suffix[start..]) }
}

fn announced(socket: &UdpSocket, target: SocketAddr, wait: Duration) -> io::Result<Vec<(IpAddr, String)>> {
    socket.send_to(&service_query(), target)?;
    socket.set_read_timeout(Some(wait))?;
    let (mut found, mut buffer) = (Vec::new(), [0; 2048]);
    while let Ok((size, source)) = socket.recv_from(&mut buffer) {
        let answers = answers_to_services(&buffer[..size]).unwrap_or_default();
        let ours = answers.into_iter().take_while(|name| name.contains("Creality") || name.contains("creality"));
        found.extend(ours.map(|name| (source.ip(), name)));
    }
    Ok(found)
}

/// Printers of Creality have a service name of their own each, so all services are asked for.
pub fn creality() -> Vec<CrealityHost> {
    let found: Vec<(IpAddr, String)> = std::thread::scope(|scope| {
        let start = |ip| {
            scope.spawn(move || {
                let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, None)?;
                socket.bind(&SocketAddr::from((ip, 0)).into())?;
                socket.set_multicast_if_v4(&ip)?;
                announced(&socket.into(), Bonjour::target_v4(), Duration::from_secs(5))
            })
        };
        let searches: Vec<_> = interfaces().into_iter().map(start).collect();
        searches.into_iter().filter_map(|s| s.join().ok()?.ok()).flatten().collect()
    });
    let mut seen = BTreeSet::new();
    let fresh = found.into_iter().filter(|(ip, _)| seen.insert(*ip));
    fresh.map(|(ip, service)| probe(&ip.to_string(), &service)).collect()
}

fn probe(ip: &str, service: &str) -> CrealityHost {
    let connection = Connection { host: ip.into(), timeout: Some(Duration::from_secs(4)), ..Default::default() };
    let info = http::agent_with_connect_timeout(&connection, Duration::from_secs(2))
        .and_then(|agent| http::response(agent.get(&http::url(ip, "info")).timeout(Duration::from_secs(4)).call()))
        .ok()
        .and_then(|reply| serde_json::from_str::<Value>(&reply.body).ok())
        .unwrap_or_default();
    let model = model_name(info["model"].as_str().unwrap_or_default()).unwrap_or("Creality");
    CrealityHost { ip: ip.into(), hostname: hostname(service), model: model.into() }
}

/// Printers of Flashforge, which answer a broadcast.
pub fn flashforge() -> Result<Vec<FlashforgeDiscoveredPrinter>> {
    let mut targets = BTreeSet::from([Ipv4Addr::BROADCAST, [192, 168, 0, 255].into(), [192, 168, 1, 255].into()]);
    targets.extend(interfaces().into_iter().map(|ip| {
        let [a, b, c, _] = ip.octets();
        Ipv4Addr::from([a, b, c, 255])
    }));
    let targets: Vec<_> = targets.into_iter().collect();
    FlashforgeDiscovery::default().discover(Ipv4Addr::UNSPECIFIED, &targets)
}

#[test]
fn a_creality_printer_answers_the_question_for_all_services() {
    let printer = UdpSocket::bind("127.0.0.1:0").unwrap();
    let target = printer.local_addr().unwrap();
    let reply = std::thread::spawn(move || {
        let mut buffer = [0; 512];
        let (size, source) = printer.recv_from(&mut buffer).unwrap();
        assert_eq!(buffer[..size], service_query());
        // The answer repeats the question, then points its name to it.
        let mut packet = buffer[..size].to_vec();
        packet[7] = 1;
        packet.extend([0xc0, 12, 0, 12, 0, 1, 0, 0, 0, 9]);
        let labels = ["_Creality-543324280CDB19", "_udp", "local"];
        let name: Vec<u8> =
            labels.iter().flat_map(|l| std::iter::once(l.len() as u8).chain(l.bytes())).chain([0]).collect();
        packet.extend((name.len() as u16).to_be_bytes());
        packet.extend(name);
        printer.send_to(&packet, source).unwrap();
    });
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let found = announced(&socket, target, Duration::from_millis(500)).unwrap();
    reply.join().unwrap();
    assert_eq!(found, [(IpAddr::from([127, 0, 0, 1]), "_Creality-543324280CDB19._udp.local".to_owned())]);
    assert_eq!(hostname(&found[0].1), "K2-DB19");
}
