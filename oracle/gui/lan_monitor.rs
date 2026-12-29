//! Xvfb harness for the public LAN entry point. Never included in the product.
use orca_device::{ConnectionMode, Discovery, PrintParams, Transport};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::PathBuf,
    sync::mpsc,
};
struct Local(TcpStream);
impl orca_gui::LanAgent for Local {
    fn media(&mut self, request: &str) -> Result<(), String> {
        writeln!(self.0, "{request}").map_err(|e| e.to_string())
    }
    fn set_bed(&mut self, temperature: i32, sequence: i32) -> Result<(), String> {
        writeln!(self.0, "{}", serde_json::json!({"bed":temperature,"sequence":sequence})).map_err(|e| e.to_string())
    }
}
impl Transport for Local {
    type Error = String;
    fn publish(&mut self, mode: ConnectionMode, _: &str, msg: &str, _: i32, _: i32) -> Result<(), String> {
        assert_eq!(mode, ConnectionMode::Lan);
        writeln!(self.0, "{msg}").map_err(|e| e.to_string())
    }
    fn start_print(&mut self, mode: ConnectionMode, p: &PrintParams) -> Result<(), String> {
        assert_eq!(mode, ConnectionMode::Lan);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&p.filename).unwrap()).unwrap();
        let mut file = zip.by_name("Metadata/plate_1.gcode").unwrap();
        let mut actual = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut actual).unwrap();
        assert_eq!(actual, std::fs::read(PathBuf::from(&p.filename).with_file_name("plate_1.gcode")).unwrap());
        let size = actual.len();
        writeln!(self.0, "{}", serde_json::json!({"params":p,"bytes":size})).map_err(|e| e.to_string())
    }
}
fn main() {
    let me = std::env::current_exe().unwrap();
    let release = me.parent().unwrap().parent().unwrap();
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a| a == "--slice") {
        let status = std::process::Command::new(release.join("orca-slicer")).args(args).status().unwrap();
        std::process::exit(status.code().unwrap_or(1));
    }
    let port = std::env::var("ORCA_GUI_DEVICE").unwrap().parse::<u16>().unwrap();
    let count = if std::env::var_os("ORCA_GUI_FLEET").is_some() { 2 } else { 1 };
    let sessions = (0..count)
        .map(|_| {
            let stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let printer = Discovery::parse(&lines.next().unwrap().unwrap()).unwrap();
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                for line in lines.map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
            orca_gui::LanSession::new(printer, rx, Local(stream.try_clone().unwrap()))
                .unwrap()
                .with_agent(Local(stream))
        })
        .collect();
    let resources = PathBuf::from(release.parent().unwrap()).join("resources");
    orca_gui::run_with_printers(&resources, &args, "", sessions).unwrap();
}
