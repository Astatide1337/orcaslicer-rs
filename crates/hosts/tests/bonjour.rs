use std::{
    net::{IpAddr, Ipv4Addr, UdpSocket},
    thread,
    time::Duration,
};

use orca_hosts::bonjour::Bonjour;

fn name(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for label in text.split('.') {
        bytes.push(label.len() as u8);
        bytes.extend_from_slice(label.as_bytes());
    }
    bytes.push(0);
    bytes
}

fn record(packet: &mut Vec<u8>, label: &str, kind: u16, data: &[u8]) {
    packet.extend(name(label));
    packet.extend(kind.to_be_bytes());
    packet.extend([0, 1, 0, 0, 0, 60]);
    packet.extend((data.len() as u16).to_be_bytes());
    packet.extend(data);
}

fn send_reply(socket: UdpSocket, reply: Vec<u8>, count: usize) -> Vec<Vec<u8>> {
    let mut questions = Vec::new();
    let mut bytes = [0; 128];
    socket.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    for _ in 0..count {
        let (len, sender) = socket.recv_from(&mut bytes).unwrap();
        questions.push(bytes[..len].to_vec());
        socket.send_to(&reply, sender).unwrap();
    }
    questions
}

#[test]
fn discovers_and_resolves_a_loopback_printer() {
    let client = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let mut dns = Bonjour::new("octoprint");
    dns.timeout = Duration::from_millis(150);
    dns.txt_keys = vec!["version".into()];

    let mut packet = vec![0, 0, 0x84, 0, 0, 0, 0, 3, 0, 0, 0, 0];
    let mut srv = vec![0, 0, 0, 0, 0, 80];
    srv.extend(name("test-printer.local"));
    let label = "My printer._octoprint._tcp.local";
    record(&mut packet, label, 33, &srv);
    record(&mut packet, label, 16, b"\x09path=jobs\x0bversion=1.2\x08secret=x");
    record(&mut packet, "test-printer.local", 1, &[127, 0, 0, 1]);

    let server = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let destination = server.local_addr().unwrap();
    let mock = thread::spawn(move || send_reply(server, packet, 1));
    let replies = dns.lookup(&client, destination).unwrap();
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].service_name, "My printer");
    assert_eq!(replies[0].hostname, "test-printer.local");
    assert_eq!(replies[0].full_address(), "127.0.0.1/jobs");
    assert_eq!(replies[0].txt["version"], "1.2");
    assert!(!replies[0].txt.contains_key("secret"));
    let mut sent = mock.join().unwrap();

    let mut packet = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
    record(&mut packet, "test-printer.local", 1, &[127, 0, 0, 1]);
    let server = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let destination = server.local_addr().unwrap();
    let mock = thread::spawn(move || send_reply(server, packet, 2));
    assert_eq!(dns.resolve(&client, destination, "test-printer.local").unwrap(), [IpAddr::V4(Ipv4Addr::LOCALHOST)]);
    sent.extend(mock.join().unwrap());

    let expected: Vec<Vec<u8>> = serde_json::from_str(
        &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../oracle/hosts/dns-queries.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(sent, expected);
}

#[test]
#[ignore = "Run manually with only the loopback interface in an isolated network namespace"]
fn joins_and_exchanges_multicast_on_loopback() {
    let (reader, group) = Bonjour::interface_v4(Ipv4Addr::LOCALHOST).unwrap();
    let (writer, _) = Bonjour::interface_v4(Ipv4Addr::LOCALHOST).unwrap();
    writer.set_multicast_ttl_v4(0).unwrap();
    writer.set_multicast_loop_v4(true).unwrap();
    reader.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    writer.send_to(b"loopback multicast test", group).unwrap();
    let mut bytes = [0; 128];
    let (size, source) = reader.recv_from(&mut bytes).unwrap();
    assert_eq!(source.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert_eq!(&bytes[..size], b"loopback multicast test");
}
