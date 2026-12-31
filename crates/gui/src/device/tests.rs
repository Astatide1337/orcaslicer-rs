//! Replay the C++ device fixtures across a loopback-only transport.
use super::*;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};

struct Mock(TcpStream, String);
impl Transport for Mock {
    type Error = String;
    fn publish(&mut self, mode: ConnectionMode, id: &str, msg: &str, qos: i32, flags: i32) -> Result<(), String> {
        assert_eq!(mode, ConnectionMode::Lan);
        assert_eq!(id, self.1);
        writeln!(&mut self.0, "{}", json!([msg, qos, flags])).map_err(|e| e.to_string())
    }
    fn start_print(&mut self, mode: ConnectionMode, params: &PrintParams) -> Result<(), String> {
        assert_eq!(mode, ConnectionMode::Lan);
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&params.filename).unwrap()).unwrap();
        assert!(archive.by_name("Metadata/plate_1.gcode").unwrap().size() > 0);
        writeln!(&mut self.0, "{}", json!(params)).map_err(|e| e.to_string())
    }
}
fn receive(reader: &mut BufReader<TcpStream>) -> Value {
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}
#[test]
fn loopback_lan() {
    let fixtures: Value = serde_json::from_str(include_str!("../../../../oracle/device/fixtures.json")).unwrap();
    // Recording new device sequences changes their order and connections, so take every local printer.
    let local = |f: &&Value| f[0]["discovery"]["connect_type"].as_str().is_some_and(|c| c != "cloud");
    let local: Vec<_> = fixtures.as_array().unwrap().iter().filter(local).collect();
    let mut outcomes = [false; 2];
    for fixture in local {
        let recorded = fixture[1]["commands"].as_array().unwrap().iter().any(|row| {
            let msg: Value = serde_json::from_str(row[0].as_str().unwrap()).unwrap();
            msg["print"]["command"] == "resume"
        });
        outcomes[usize::from(recorded)] = true;
        replay(&fixture[0], &fixture[1], recorded);
    }
    assert_eq!(outcomes, [true, true], "need accepting and rejecting LAN recordings");
}
fn replay(case: &Value, expected: &Value, recorded: bool) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let mut server = BufReader::new(listener.accept().unwrap().0);
    server.get_ref().set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
    let mut reader = BufReader::new(client.try_clone().unwrap());
    let (tx, rx) = mpsc::channel();
    let link = LanSession::new(
        Discovery::parse(&case["discovery"].to_string()).unwrap(),
        rx,
        Mock(client, case["discovery"]["dev_id"].as_str().unwrap().into()),
    )
    .unwrap();
    let mut monitor = Monitor::new(link, Path::new("../../resources"));
    monitor.sequence = case["sequence"].as_i64().unwrap() as i32;
    let deliver =
        |server: &mut BufReader<TcpStream>, reader: &mut BufReader<TcpStream>, monitor: &mut Monitor, value: &Value| {
            writeln!(server.get_mut(), "{value}").unwrap();
            tx.send(receive(reader).to_string()).unwrap();
            monitor.poll().unwrap();
        };
    deliver(
        &mut server,
        &mut reader,
        &mut monitor,
        &json!({"print":{"command":"push_status","gcode_state":"RUNNING"}}),
    );
    for (i, report) in case["messages"].as_array().unwrap().iter().enumerate() {
        deliver(&mut server, &mut reader, &mut monitor, report);
        let state = json!(monitor.device.status);
        for key in ["progress", "bed", "fans", "hms", "remaining_seconds", "print_error", "job_state"] {
            assert_eq!(state[key], expected["states"][i][key], "{i} {key}");
        }
    }
    monitor.send(Command::Pause).unwrap();
    assert_eq!(monitor.send(Command::Resume).is_ok(), recorded, "recorded Resume");
    monitor.send(Command::Stop).unwrap();
    for command in &expected["commands"].as_array().unwrap()[..2 + usize::from(recorded)] {
        assert_eq!(receive(&mut server), *command);
    }
    // Use the input vector for each control and its independently recorded wire row.
    for input in case["commands"].as_array().unwrap() {
        let int = |i: usize| input[i].as_i64().unwrap() as i32;
        let (command, wire) = match input[0].as_str().unwrap() {
            "nozzle" => (Command::SetNozzle { extruder_index: int(1), target_temp: int(2) }, "set_nozzle_temp"),
            "chamber" => (Command::SetChamber(int(1)), "set_ctt"),
            "speed" => (Command::PrintSpeed(int(1)), "print_speed"),
            "fan" => {
                let legacy = input[3].as_bool().unwrap();
                (Command::Fan { index: int(1), speed: int(2), legacy }, if legacy { "gcode_line" } else { "set_fan" })
            }
            _ => continue,
        };
        let (row, msg) = expected["commands"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|r| {
                let msg: Value = serde_json::from_str(r[0].as_str().unwrap()).unwrap();
                (msg["print"]["command"] == wire).then_some((r, msg))
            })
            .unwrap();
        monitor.sequence = msg["print"]["sequence_id"].as_str().unwrap().parse().unwrap();
        monitor.send(command).unwrap();
        assert_eq!(receive(&mut server), *row);
    }
    if let Some(cli) = std::env::var_os("ORCA_LAN_CLI") {
        let cli = PathBuf::from(cli).canonicalize().unwrap();
        let root = cli.parent().unwrap().parent().unwrap().join("resources");
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(&root);
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        app.start_profiles().unwrap();
        app.install_printer("BBL", "Bambu Lab A1", "0.4").unwrap();
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        app.editor.command("arrange").unwrap();
        let job = job::Job::start(app.editor.scene.clone(), app.editor.revision, cli, false);
        let out = loop {
            match job.events.recv().unwrap() {
                job::Event::Done(result) => break (*result).unwrap(),
                job::Event::Issue(text, _, false) => panic!("{text}"),
                _ => {}
            }
        };
        let message = json!({"print":{"command":"push_status","gcode_state":"IDLE","sdcard":true,"job_attr":0,"ams":{"ams":[{"id":"0","tray":[{"id":"1","tray_type":"PLA","tray_color":"00FF00FF"}]}]}}});
        deliver(&mut server, &mut reader, &mut monitor, &message);
        let status = &monitor.device.status;
        let dialog = mapping::Dialog::new(&app.editor, app.settings.bundle.as_ref(), status, &out, &root, "N2S");
        let notices = dialog.check(status, &monitor.blacklist, &json!({}));
        assert!(dialog.allowed(&notices), "{notices:?}");
        let params = dialog.params(&monitor.link.printer, &out, &app.editor, status).unwrap();
        monitor.start(params.clone()).unwrap();
        assert!(monitor.start(params).is_err());
        let sent = receive(&mut server);
        assert_eq!(sent["dev_id"], case["discovery"]["dev_id"]);
        assert_eq!(sent["print_type"], "from_normal");
        assert_eq!(sent["plate_index"], 1);
        assert_eq!(sent["ams_mapping"], "[1]");
        assert_eq!(sent["ams_mapping2"], r#"[{"ams_id":0,"slot_id":1}]"#);
        app.editor.revision += 1;
        assert!(!dialog.current(&app.editor, &monitor.device.status));
    }
    drop(tx);
    monitor.poll().unwrap();
    assert!(!monitor.live);
}

#[test]
fn speed_dial_ams_sync_uses_the_selected_printer_report() {
    let root = tempfile::tempdir().unwrap();
    let mut app = App::new(root.path());
    app.settings.bundle = Some(orca_presets::PresetBundle::default());
    let ctx = Context::default();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let _server = listener.accept().unwrap();
    let fixtures: Value = serde_json::from_str(include_str!("../../../../oracle/device/fixtures.json")).unwrap();
    let printer = fixtures
        .as_array()
        .unwrap()
        .iter()
        .map(|case| &case[0]["discovery"])
        .find(|d| d["connect_type"].as_str().is_some_and(|s| s != "cloud"))
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let link = LanSession::new(
        Discovery::parse(&printer.to_string()).unwrap(),
        rx,
        Mock(client, printer["dev_id"].as_str().unwrap().into()),
    )
    .unwrap();
    let mut monitor = Monitor::new(link, root.path());
    tx.send(json!({"print":{"command":"push_status","mc_percent":0}}).to_string()).unwrap();
    monitor.poll().unwrap();
    app.monitor = Some(monitor);
    app.command("sync_ams", "", &ctx);
    let (_, message) = app.settings.profiles.tools.sync_warning.take().unwrap();
    assert!(message.contains("no filament system"), "{message}");
    let mut monitor = app.monitor.take().unwrap();
    tx.send(json!({"print":{"command":"push_status","gcode_state":"IDLE"}}).to_string()).unwrap();
    monitor.poll().unwrap();
    app.monitor = Some(monitor);
    app.command("sync_ams", "", &ctx);
    let (_, message) = app.settings.profiles.tools.sync_warning.take().unwrap();
    assert!(message.contains("no filament system"), "{message}");
    let mut monitor = app.monitor.take().unwrap();
    tx.send(json!({"print":{"command":"push_status","gcode_state":"IDLE","ams":{"ams_exist_bits":"1","tray_exist_bits":"2","ams":[{"id":"0","tray":[{"id":"0"},{"id":"1","tray_type":"PLA","tray_info_idx":"GFL99","tray_color":"00FF00FF"}]}]}}}).to_string()).unwrap();
    monitor.poll().unwrap();
    assert_eq!(monitor.sync_trays().iter().filter(|t| t.ready).count(), 1);
    let readiness = &mut monitor.device.status.readiness;
    let nozzle = orca_device::Nozzle { material: "brass", ..Default::default() };
    readiness.nozzles = vec![nozzle];
    app.monitor = Some(monitor);
    app.command("sync_ams", "", &ctx);
    let (_, message) = app.settings.profiles.tools.sync_warning.take().unwrap();
    assert!(message.contains("Printer not connected"), "{message}");
    let mut monitor = app.monitor.take().unwrap();
    monitor.device.status.readiness.nozzles[0].material = "";
    app.monitor = Some(monitor);
    app.command("sync_ams", "", &ctx);
    assert!(app.settings.profiles.tools.active(), "missing AMS dialog");
    assert!(app.settings.profiles.tools.sync_warning.is_none());
}

#[test]
fn motion_buttons_publish_upstream_commands() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let mut server = BufReader::new(listener.accept().unwrap().0);
    server.get_ref().set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
    let discovery = json!({"dev_name":"x","dev_ip":"127.0.0.1","dev_id":"test","dev_type":"N2S",
        "dev_signal":"","connect_type":"lan","bind_state":"free","sec_link":"","ssdp_version":"",
        "connection_name":""});
    let (tx, rx) = mpsc::channel();
    let link = LanSession::new(Discovery::parse(&discovery.to_string()).unwrap(), rx, Mock(client, "test".into()));
    let mut monitor = Monitor::new(link.unwrap(), Path::new("../../resources"));
    tx.send(json!({"print":{"command":"push_status","gcode_state":"IDLE"}}).to_string()).unwrap();
    monitor.poll().unwrap();
    let mut sent = |monitor: &mut Monitor, motion| {
        monitor.run_motion(motion, false).unwrap();
        let row = receive(&mut server);
        serde_json::from_str::<Value>(row[0].as_str().unwrap()).unwrap()["print"].clone()
    };
    assert_eq!(sent(&mut monitor, motion::Motion::Home)["param"], "G28 \n");
    // A bed-slinger turns Y and Z round.
    assert_eq!(
        sent(&mut monitor, motion::Motion::Move("Y", 10.))["param"],
        "M211 S \nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91 \nG1 Y-10.0 F3000\nM1002 pop_ref_mode\nM211 R\n"
    );
    assert_eq!(sent(&mut monitor, motion::Motion::Move("E", -10.))["param"], "M83 \nG0 E-10.0 F900\n");
    let extrude = sent(&mut monitor, motion::Motion::Extrude { index: 1, length: 10 });
    assert_eq!((&extrude["command"], &extrude["extruder_index"]), (&json!("set_extrusion_length"), &json!(1)));
    let select = sent(&mut monitor, motion::Motion::SelectExtruder(1));
    assert_eq!((&select["command"], &select["extruder_index"]), (&json!("select_extruder"), &json!(1)));
    assert_eq!(sent(&mut monitor, motion::Motion::RetrySwitch)["param"], "resume");
    assert_eq!(sent(&mut monitor, motion::Motion::QuitSwitch)["param"], "abort");
    // Two extruders, the left one in use after a change that failed.
    tx.send(json!({"print":{"command":"push_status","device":{"extruder":{"state":0x3012}}}}).to_string()).unwrap();
    monitor.poll().unwrap();
    let s = &monitor.device.status;
    assert_eq!((s.extruder_count(), s.current_extruder(), s.switch_state()), (2, 1, 3));
    // Neither of the hot nozzles is in use while the printer changes them.
    let mut hot = |state: i32| {
        let info = json!([{"id":0,"temp":220},{"id":1,"temp":220}]);
        let report = json!({"print":{"command":"push_status","device":{"extruder":{"state":state,"info":info}}}});
        tx.send(report.to_string()).unwrap();
        monitor.poll().unwrap();
        motion::extrude(&monitor.device.status, 10).is_some()
    };
    assert!(hot(0x12));
    assert!(!hot(0x20F2));
    assert!(hot(0x02));
}
