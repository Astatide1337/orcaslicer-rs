use std::{env, path::PathBuf};

use orca_hosts::{
    AstroBox, Connection, CrealityPrint, DigestCredentials, Duet, ElegooLink, Esp3d, FlashAir, Flashforge, HostError,
    Mks, Moonraker, Obico, OctoPrint, PostUploadAction, PrintHost, PrinterOs, Progress, PrusaHost, PrusaService,
    Repetier, SimplyPrint, SimplyPrintTokens, UltiMaker, Upload, UploadObserver,
};
use serde_json::json;

#[derive(Default)]
struct Observer {
    cancel: bool,
    events: Vec<(String, String)>,
    maximum: u64,
}

impl UploadObserver for Observer {
    fn progress(&mut self, progress: Progress) -> bool {
        assert!(progress.uploaded <= progress.total);
        self.maximum = self.maximum.max(progress.uploaded);
        self.cancel
    }

    fn info(&mut self, tag: &str, message: &str) {
        self.events.push((tag.into(), message.into()));
    }
}

fn main() {
    let args: Vec<_> = env::args().collect();
    assert_eq!(args.len(), 11);
    let address = args[2].strip_prefix("http://127.0.0.1:").or_else(|| args[2].strip_prefix("https://127.0.0.1:"));
    assert!(address.and_then(|address| address.split('/').next()?.parse::<u16>().ok()).is_some());
    let mut connection = Connection {
        host: args[2].clone(),
        api_key: args[3].clone(),
        ca_file: (!args[10].is_empty()).then(|| PathBuf::from(&args[10])),
        timeout: (args[4] == "timeout").then(|| std::time::Duration::from_secs(1)),
    };
    let host: Box<dyn PrintHost> = match args[1].as_str() {
        "creality" => Box::new(CrealityPrint(connection)),
        "ultimaker" => {
            connection.host = connection.host.trim_start_matches("http://").into();
            Box::new(UltiMaker {
                connection,
                credentials: DigestCredentials { username: "mock-user".into(), password: "mock-password".into() },
            })
        }
        "elegoo-cc2" | "elegoo-cc" | "elegoo" => Box::new(ElegooLink {
            connection,
            model: match args[1].as_str() {
                "elegoo-cc2" => "Elegoo Centauri 2",
                "elegoo-cc" => "Elegoo Centauri Carbon",
                _ => "",
            }
            .into(),
            serial_number: Default::default(),
        }),
        "simplyprint" => {
            use std::net::ToSocketAddrs;
            for name in ["simplyprint.io", "api.simplyprint.io"] {
                let addresses: Vec<_> = (name, 443).to_socket_addrs().unwrap().collect();
                assert!(!addresses.is_empty() && addresses.iter().all(|a| a.ip().is_loopback()));
            }
            connection.host = "https://simplyprint.io".into();
            Box::new(SimplyPrint {
                api: "https://api.simplyprint.io".into(),
                tokens: std::sync::Mutex::new(SimplyPrintTokens {
                    access_token: connection.api_key.clone(),
                    refresh_token: "mock-refresh".into(),
                }),
                connection,
            })
        }
        "printeros" => Box::new(PrinterOs { connection, printer_model: "Mock Model".into() }),
        "octoprint" => Box::new(OctoPrint(connection)),
        "moonraker" => Box::new(Moonraker(connection)),
        "astrobox" => Box::new(AstroBox(connection)),
        "duet" => Box::new(Duet(connection)),
        "flashair" => Box::new(FlashAir(connection)),
        "flashforge-legacy" => {
            connection.host = "127.0.0.1".into();
            Box::new(Flashforge { connection, serial_number: String::new(), klipper: false })
        }
        "flashforge" => Box::new(Flashforge { connection, serial_number: "dummy-serial".into(), klipper: false }),
        "mks" => {
            connection.host = "127.0.0.1".into();
            Box::new(Mks(connection))
        }
        "esp3d" => {
            connection.host = connection.host.trim_start_matches("http://").into();
            Box::new(Esp3d(connection))
        }
        "obico" => Box::new(Obico { connection, printer_id: "test-printer".into() }),
        "repetier" => Box::new(Repetier { connection, printer: "test-printer".into() }),
        "prusalink" | "prusalink-digest" | "prusaconnect" | "sl1" => Box::new(PrusaHost {
            connection,
            service: match args[1].as_str() {
                "prusaconnect" => PrusaService::Connect,
                "sl1" => PrusaService::Sl1,
                _ => PrusaService::Link,
            },
            language: "en_US".into(),
            digest: (args[1] == "prusalink-digest")
                .then(|| DigestCredentials { username: "mock-user".into(), password: "mock-password".into() }),
        }),
        other => panic!("Unknown host {other}"),
    };
    let mut observer = Observer { cancel: args[9] == "cancel", ..Observer::default() };
    let mut storages = Vec::new();
    let mut list = None;
    let operation = args[4].as_str();
    let result = match operation {
        "test" | "timeout" => host.test(),
        "groups" => host.groups().map(|items| list = Some(items)),
        "printers" => host.printers().map(|items| list = Some(items)),
        "storages" => host.storages().map(|items| storages.extend(items.into_iter().map(|s| (s.path, s.name)))),
        _ => {
            let upload = Upload {
                use_3mf: false,
                source: PathBuf::from(&args[5]),
                destination: args[6].clone(),
                storage: args[7].clone(),
                group: args[7].clone(),
                action: match operation {
                    "print" => PostUploadAction::StartPrint,
                    "queue" => PostUploadAction::QueuePrint,
                    "simulate" => PostUploadAction::StartSimulation,
                    _ => PostUploadAction::None,
                },
                extended: [
                    ("plateindex".into(), args[8].clone()),
                    ("project".into(), args[7].clone()),
                    ("timeLapse".into(), "1".into()),
                    ("heatedBedLeveling".into(), "1".into()),
                    ("bedType".into(), "6".into()),
                ]
                .into(),
            };
            host.upload(&upload, &mut observer)
        }
    };
    let ok = result.is_ok() && (operation != "storages" || !storages.is_empty());
    if ok && args[1] != "flashforge-legacy" && matches!(operation, "print" | "upload" | "queue") {
        assert!(observer.maximum > 0);
    }
    if let Err(HostError::Message(message)) = result {
        observer.events.push(("error".into(), message));
    }
    let mut data = json!({"ok": ok, "events": observer.events, "storages": storages});
    if let Some(list) = list {
        data["list"] = json!(list);
    }
    println!("{data}");
}
