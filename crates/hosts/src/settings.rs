//! Headless host selection from upstream `slic3r/Utils/PrintHost.cpp`.

use std::path::Path;

use orca_config::{
    DynamicConfig,
    enums::{AuthorizationType, ConfigEnum, GCodeFlavor, PrintHostType, PrinterTechnology},
};

use crate::{
    AstroBox, Connection, CrealityPrint, DigestCredentials, Duet, ElegooLink, Esp3d, FlashAir, Flashforge, Mks,
    Moonraker, Obico, OctoPrint, PrintHost, PrinterOs, PrusaHost, PrusaService, Repetier, Result, SimplyPrint,
    SimplyPrintTokens, UltiMaker, http, simplyprint::kept,
};

const SIMPLYPRINT: &str = "simplyprint_oauth.json";
const PRINTER_OS: &str = "3dprinteros_api_cred.json";

/// `PrintHost::get_print_host`. The logins of the cloud services are in the folder with the user's data.
pub fn from_config(config: &DynamicConfig, language: &str, data: Option<&Path>) -> Result<Box<dyn PrintHost>> {
    let option = |key| config.get(key).and_then(|opt| opt.get_int().ok());
    let string = |key| config.string(key).unwrap_or_default().to_string();
    let connection = connection(config);
    let fff =
        option("printer_technology").unwrap_or(PrinterTechnology::Fff.to_i32()) == PrinterTechnology::Fff.to_i32();
    let host = option("host_type").unwrap_or(PrintHostType::OctoPrint.to_i32());
    let kind = PrintHostType::from_i32(host);
    if !fff || matches!(kind, Some(PrintHostType::PrusaLink | PrintHostType::PrusaConnect)) {
        let digest = (option("printhost_authorization_type") == Some(AuthorizationType::UserPassword.to_i32()))
            .then(|| DigestCredentials { username: string("printhost_user"), password: string("printhost_password") });
        let service = if !fff {
            PrusaService::Sl1
        } else if kind == Some(PrintHostType::PrusaConnect) {
            PrusaService::Connect
        } else {
            PrusaService::Link
        };
        return Ok(Box::new(PrusaHost { connection, service, language: language.into(), digest }));
    }

    Ok(match kind {
        Some(PrintHostType::UltiMaker) => Box::new(UltiMaker {
            connection,
            credentials: DigestCredentials {
                username: string("printhost_user"),
                password: string("printhost_password"),
            },
        }),
        Some(PrintHostType::OctoPrint) => Box::new(OctoPrint(connection)),
        Some(PrintHostType::ElegooLink) => {
            Box::new(ElegooLink { connection, model: string("printer_model"), serial_number: Default::default() })
        }
        Some(PrintHostType::SimplyPrint) => Box::new(SimplyPrint {
            connection: Connection { host: "https://simplyprint.io".into(), ..connection },
            api: "https://api.simplyprint.io".into(),
            tokens: {
                let kept = kept(data.map(|d| d.join(SIMPLYPRINT)).as_deref(), ["access_token", "refresh_token"]);
                let tokens =
                    kept.map(|[access_token, refresh_token]| SimplyPrintTokens { access_token, refresh_token });
                tokens.unwrap_or_default().into()
            },
            session: data.map(|d| d.join(SIMPLYPRINT)),
        }),
        Some(PrintHostType::N3DPrinterOs) => {
            let session = data.map(|d| d.join(PRINTER_OS));
            // `load_api_session` replaces the key in the settings.
            let api_key = kept(session.as_deref(), ["session", "email"]).map(|[key, _]| key).unwrap_or_default();
            let connection = Connection { api_key, ..connection };
            Box::new(PrinterOs { connection, printer_model: string("printer_model"), session })
        }
        Some(PrintHostType::CrealityPrint) => Box::new(CrealityPrint(connection)),
        Some(PrintHostType::Moonraker) => Box::new(Moonraker(connection)),
        Some(PrintHostType::Duet) => Box::new(Duet(connection)),
        Some(PrintHostType::FlashAir) => Box::new(FlashAir(connection)),
        Some(PrintHostType::Flashforge) => Box::new(Flashforge {
            connection,
            serial_number: string("flashforge_serial_number"),
            klipper: option("gcode_flavor") == Some(GCodeFlavor::Klipper.to_i32()),
        }),
        Some(PrintHostType::AstroBox) => Box::new(AstroBox(connection)),
        Some(PrintHostType::Repetier) => Box::new(Repetier { connection, printer: string("printhost_port") }),
        Some(PrintHostType::Mks) => Box::new(Mks(connection)),
        Some(PrintHostType::Esp3D) => Box::new(Esp3d(connection)),
        Some(PrintHostType::Obico) => Box::new(Obico { connection, printer_id: string("printhost_port") }),
        _ => {
            let name = PrintHostType::MAP.name(host).map_or_else(|| host.to_string(), str::to_owned);
            return Err(http::error(format!("Unsupported print host: {name}")));
        }
    })
}

pub fn web_ui_url(config: &DynamicConfig) -> String {
    let url = config
        .string("print_host_webui")
        .filter(|s| !s.is_empty())
        .or_else(|| config.string("print_host"))
        .unwrap_or_default();
    let lowercase = url.to_ascii_lowercase();
    if url.is_empty() || lowercase.starts_with("http") || lowercase.starts_with("file:") {
        url.into()
    } else {
        format!("http://{url}")
    }
}

pub fn connection(config: &DynamicConfig) -> Connection {
    Connection {
        host: config.string("print_host").unwrap_or_default().into(),
        api_key: config.string("printhost_apikey").unwrap_or_default().into(),
        ca_file: config.string("printhost_cafile").filter(|s| !s.is_empty()).map(Into::into),
        timeout: None,
    }
}
