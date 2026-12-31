use orca_device::{
    ConnectionMode, MachineStatus, PrintParams, Transport,
    lan::{Event, Ports, Printer, Session, discover},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader},
    net::{Ipv4Addr, UdpSocket},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Fixture(Child);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[track_caller]
fn eventually<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(result) = check() {
            return result;
        }
        assert!(Instant::now() < until, "timed out waiting for loopback printer");
        thread::sleep(Duration::from_millis(20));
    }
}

fn commands(dir: &Path) -> Vec<Value> {
    fs::read_to_string(dir.join("mqtt"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn outcome(session: &mut Session) -> Result<(), String> {
    eventually(|| match session.event() {
        Some(Event::TransferFinished(result)) => Some(result),
        Some(Event::Offline(reason)) => panic!("{reason}"),
        _ => None,
    })
}

fn offline(session: &mut Session) -> String {
    eventually(|| match session.event() {
        Some(Event::Offline(reason)) => Some(reason),
        _ => None,
    })
}

#[test]
fn native_bambu_session_over_loopback() {
    let dir = tempfile::tempdir().unwrap();
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let udp = socket.local_addr().unwrap().port();
    drop(socket);
    let listener = discover(Ipv4Addr::LOCALHOST, [udp, 0]);
    let printer_dir = dir.path().join("printer");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/gui/bambu_lan.py");
    let mut fixture = Fixture(
        Command::new("python3")
            .arg(script)
            .arg(&printer_dir)
            .arg(udp.to_string())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(fixture.0.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let ports: Vec<u16> = line.split_whitespace().map(|port| port.parse().unwrap()).collect();
    let ports = Ports { mqtt: ports[0], ftps: ports[1] };
    let discovered = listener.reports.recv_timeout(Duration::from_secs(4)).unwrap().unwrap();
    assert_eq!(discovered.dev_name, "Loopback Bambu");
    assert_eq!(discovered.dev_type, "N2S");
    assert_eq!(discovered.dev_ip, "127.0.0.1");
    let mut printer = Printer {
        name: discovered.dev_name,
        ip: discovered.dev_ip.parse().unwrap(),
        serial: discovered.dev_id,
        model: discovered.dev_type,
        code: "wrong".into(),
    };
    let saved = dir.path().join("saved");
    // Another printer at a mistyped address. Its certificate must not be taken for the one of this printer.
    fs::write(printer_dir.join("rotate"), "").unwrap();
    let (mut denied, _) = Session::connect(printer.clone(), saved.clone(), ports).unwrap();
    assert!(offline(&mut denied).contains("rejected the access code"));
    assert!(Printer::saved(&saved).is_empty());
    assert!(!saved.join(format!("{}.der", printer.serial)).exists());
    drop(denied);
    fs::remove_file(printer_dir.join("rotate")).unwrap();

    printer.code = "82465931".into();
    let (mut session, reports) = Session::connect(printer.clone(), saved.clone(), ports).unwrap();
    let receive_status = || {
        let text = reports.recv_timeout(Duration::from_secs(6)).unwrap();
        let mut status = MachineStatus::default();
        status.apply(&text).unwrap();
        assert_eq!(status.print_state, "IDLE");
        assert_eq!(status.bed[0], 54.5);
    };
    receive_status();
    assert_eq!(Printer::saved(&saved)[0].serial, printer.serial);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = saved.join(format!("{}.json", printer.serial));
        assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    fs::write(printer_dir.join("drop"), "").unwrap();
    assert!(offline(&mut session).contains("Reconnecting"));
    assert!(session.publish(ConnectionMode::Lan, &printer.serial, "{}", 0, 0).is_err());
    receive_status();
    let snapshots: Vec<_> = commands(&printer_dir).iter().map(|v| v["pushing"]["sequence_id"].clone()).collect();
    assert_eq!(snapshots.len(), 2);
    assert_ne!(snapshots[0], snapshots[1]);
    eventually(|| printer_dir.join("pings").exists().then_some(()));

    let path = dir.path().join("sliced.3mf");
    let bytes = b"Fixture for comparing the exact uploaded project bytes\0\xfe\xff".repeat(9000);
    fs::write(&path, &bytes).unwrap();
    let params = PrintParams {
        filename: path.to_str().unwrap().into(),
        task_name: "My test".into(),
        plate_index: 2,
        task_bed_leveling: true,
        ams_mapping: "[1,-1]".into(),
        ..Default::default()
    };
    session.upload(&params, false).unwrap();
    outcome(&mut session).unwrap();
    assert_eq!(commands(&printer_dir).len(), 2);
    let uploaded = || {
        fs::read_dir(&printer_dir)
            .unwrap()
            .flatten()
            .map(|item| item.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "3mf"))
            .collect::<Vec<_>>()
    };
    let file = uploaded();
    assert_eq!(file.len(), 1);
    assert_eq!(fs::read(&file[0]).unwrap(), bytes);

    fs::write(printer_dir.join("pasv"), "").unwrap();
    session.start_print(ConnectionMode::Lan, &params).unwrap();
    outcome(&mut session).unwrap();
    let published = commands(&printer_dir);
    let print = &published.last().unwrap()["print"];
    assert_eq!(print["command"], "project_file");
    assert_eq!(print["param"], "Metadata/plate_2.gcode");
    assert_eq!(print["ams_mapping"], json!([1, -1]));
    assert_eq!(print["bed_leveling"], true);
    let name = print["url"].as_str().unwrap().strip_prefix("file:///sdcard/").unwrap();
    assert_eq!(fs::read(printer_dir.join(name)).unwrap(), bytes);
    // Python ends its lines with \r\n on Windows.
    let reused = fs::read_to_string(printer_dir.join("reused")).unwrap();
    assert_eq!(reused.lines().collect::<Vec<_>>(), ["true", "true"]);

    fs::write(printer_dir.join("slow"), "").unwrap();
    fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(32 * 1024 * 1024).unwrap();
    session.upload(&params, true).unwrap();
    let partial = eventually(|| session.progress().filter(|(sent, total, _)| *sent > 0 && sent < total));
    assert!(partial.0 > 0);
    session.cancel();
    assert_eq!(outcome(&mut session).unwrap_err(), "Upload canceled.");
    eventually(|| printer_dir.join("deleted").exists().then_some(()));
    assert_eq!(uploaded().len(), 2);
    assert_eq!(commands(&printer_dir).len(), 3);
    fs::remove_file(printer_dir.join("slow")).unwrap();

    fs::write(printer_dir.join("reject"), "").unwrap();
    session
        .publish(ConnectionMode::Lan, &printer.serial, r#"{"print":{"command":"pause","sequence_id":"20001"}}"#, 0, 0)
        .unwrap();
    let message = eventually(|| match session.event() {
        Some(Event::Notice(message)) => Some(message),
        _ => None,
    });
    assert!(message.contains("Developer Mode"));

    let pin = saved.join(format!("{}.der", printer.serial));
    let original = fs::read(&pin).unwrap();
    fs::write(printer_dir.join("rotate"), "").unwrap();
    fs::write(printer_dir.join("drop"), "").unwrap();
    assert!(offline(&mut session).contains("Reconnecting"));
    assert!(offline(&mut session).contains("certificate changed"));
    assert_eq!(fs::read(pin).unwrap(), original);
    assert!(!printer_dir.join("faults").exists());
}
