use super::*;
use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
    thread,
};
use zip::write::SimpleFileOptions;

fn contents(entries: &[i32]) -> File {
    let mut zip = zip::ZipWriter::new(tempfile::tempfile().unwrap());
    for index in entries {
        zip.start_file(format!("Metadata/plate_{index}.gcode"), SimpleFileOptions::default()).unwrap();
        writeln!(zip, "; plate {index}").unwrap();
    }
    let mut file = zip.finish().unwrap();
    file.rewind().unwrap();
    file
}

fn request(socket: &mut TcpStream) -> (String, String, Vec<u8>) {
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut reader = BufReader::new(socket);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let path = line.split_whitespace().nth(1).unwrap().to_owned();
    let mut headers = String::new();
    loop {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        headers.push_str(&line);
    }
    let size = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap())
        })
        .unwrap_or_default();
    let mut body = vec![0; size];
    reader.read_exact(&mut body).unwrap();
    (path, headers, body)
}

fn respond(socket: &mut TcpStream, status: u16, body: &str) {
    write!(socket, "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
        .unwrap();
}

fn fake() -> (MoonrakerAgent, TcpListener) {
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let agent = MoonrakerAgent(Connection {
        host: server.local_addr().unwrap().to_string(),
        api_key: "loopback".into(),
        timeout: Some(Duration::from_secs(3)),
        ..Default::default()
    });
    (agent, server)
}

#[test]
fn upstream_file_names() {
    let long = "é".repeat(150);
    let expected = format!("{}.gcode", "é".repeat(122));
    for (job, filename) in [
        ("Cable clip #2; v\"3\"*", "Cable clip _2_ v_3__.gcode"),
        ("Bracket 1/2", "Bracket 1_2.gcode"),
        ("A: frame", "A: frame.gcode"),
        ("Bob's", "Bob's.gcode"),
        (
            "Bob's \"best\" frame (v2) [final] {é} <x> |y| ?!&%$@=+,~`",
            "Bob's _best_ frame (v2) [final] {é} <x> |y| ?!&%$@=+,~`.gcode",
        ),
        ("x\nM104 S300", "x_M104 S300.gcode"),
        (" .Cube", "Cube.gcode"),
        (".1234.0.3mf", "1234.0.gcode"),
        (&long, &expected),
    ] {
        assert_eq!(upload_name(job, false), filename);
    }
}

#[test]
fn upstream_selected_plate_or_only_plate() {
    for (plates, expected) in [(&[1, 2][..], Some("; plate 2\n")), (&[1], Some("; plate 1\n")), (&[1, 3], None)] {
        let gcode = extract_plate(contents(plates), 2).ok().map(|mut file| {
            let mut gcode = String::new();
            file.read_to_string(&mut gcode).unwrap();
            gcode
        });
        assert_eq!(gcode.as_deref(), expected);
    }
}

#[test]
fn upstream_start_and_send_only_requests() {
    for (accepts_3mf, start, rejected, bundle) in [
        (false, true, false, true),
        (false, false, false, true),
        (true, true, false, true),
        (true, false, false, true),
        (false, true, true, true),
        (false, true, false, false),
        (false, false, false, false),
    ] {
        let (agent, server) = fake();
        let endpoint = server.local_addr().unwrap();
        let name = if accepts_3mf { "Cube.gcode.3mf" } else { "Cube.gcode" };
        let (tx, rx) = mpsc::channel();
        let fake = thread::spawn(move || {
            for _ in 0..=(start as usize) {
                let (mut socket, _) = server.accept().unwrap();
                let request = request(&mut socket);
                let status = if rejected && request.0 == "/printer/print/start" { 409 } else { 200 };
                respond(&mut socket, status, "{}");
                tx.send(request).unwrap();
            }
        });
        let file = if bundle {
            contents(&[1, 2])
        } else {
            let mut file = tempfile::tempfile().unwrap();
            file.write_all(b"G28\n").unwrap();
            file.rewind().unwrap();
            file
        };
        let result = agent.upload(
            file,
            MoonrakerJob {
                source_name: if bundle { ".1234.0.3mf" } else { "sent.gcode" },
                project_name: if accepts_3mf { "Cube.gcode.3mf" } else { "Cube" },
                plate: 2,
                accepts_3mf,
                start,
            },
            &mut (),
        );
        assert_eq!(result.is_err(), rejected, "{endpoint}");
        let (path, headers, body) = rx.recv().unwrap();
        assert_eq!(path, "/server/files/upload");
        assert!(headers.to_ascii_lowercase().contains("x-api-key: loopback"));
        assert!(body.windows(name.len() + 11).any(|bytes| bytes == format!("filename=\"{name}\"").as_bytes()));
        let expected: &[u8] = if !bundle {
            b"G28\n"
        } else if accepts_3mf {
            b"PK\x03\x04"
        } else {
            b"; plate 2\n"
        };
        assert!(body.windows(expected.len()).any(|bytes| bytes == expected));
        assert!(!body.windows(10).any(|bytes| bytes == b"; plate 1\n"));
        if start {
            let (path, _, body) = rx.recv().unwrap();
            assert_eq!(path, "/printer/print/start");
            assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!({"filename":name}));
        }
        fake.join().unwrap();
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn status_reports_gcodes_free_space_and_disconnect_closes_websocket() {
    for free in [json!(6e9), json!(0), Value::Null] {
        let (agent, server) = fake();
        let available = free.as_f64().is_some_and(|free| free > 0.);
        let fixture = thread::spawn(move || {
            for (expected, response) in [
                ("/server/info", json!({"result":{"machine_name":"Test printer"}})),
                (
                    "/printer/objects/query?print_stats&virtual_sdcard&extruder&heater_bed&fan",
                    json!({"result":{"status":{}}}),
                ),
            ] {
                let (mut socket, _) = server.accept().unwrap();
                assert_eq!(request(&mut socket).0, expected);
                respond(&mut socket, 200, &response.to_string());
            }
            let (socket, _) = server.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut ws = tungstenite::accept(socket).unwrap();
            let identify: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(identify["method"], "server.connection.identify");
            for (expected, response) in [
                ("/printer/objects/list", json!({"result":{"objects":["extruder1","probe","toolhead"]}})),
                ("/server/files/directory?path=gcodes", json!({"result":{"disk_usage":{"free":free}}})),
            ] {
                let (mut socket, _) = server.accept().unwrap();
                assert_eq!(request(&mut socket).0, expected);
                respond(&mut socket, 200, &response.to_string());
            }
            let subscribe: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(
                subscribe,
                json!({"jsonrpc":"2.0","id":1,"method":"printer.objects.subscribe",
                "params":{"objects":{"extruder1":null,"print_stats":null,"toolhead":null,"virtual_sdcard":null}}})
            );
            ws.send(Message::Text(
                json!({"id":1,"result":{"status":{"print_stats":{"state":"printing"},
                "toolhead":{"homed_axes":"XY"}}}})
                .to_string(),
            ))
            .unwrap();
            assert!(matches!(ws.read().unwrap(), Message::Close(Some(CloseFrame { code: CloseCode::Away, .. }))));
            let _ = ws.flush();
        });
        let stream = agent.connect();
        assert!(matches!(stream.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            MoonrakerEvent::Connected { name, .. } if name == "Test printer"));
        let MoonrakerEvent::Status(report) = stream.events.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!("expected the first status");
        };
        assert_eq!(report["print"]["sdcard"], available);
        assert_eq!(report["print"]["home_flag"], 3 | (i32::from(available) << 8));
        assert_eq!(report["print"]["gcode_state"], "RUNNING");
        drop(stream);
        fixture.join().unwrap();
    }
}
