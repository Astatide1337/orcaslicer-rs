//! Headless host selection from upstream `slic3r/Utils/PrintHost.cpp`.

use orca_config::{
    DynamicConfig,
    enums::{AuthorizationType, ConfigEnum, PrintHostType, PrinterTechnology},
};

use crate::{
    AstroBox, Connection, Duet, Esp3d, FlashAir, Mks, Moonraker, Obico, OctoPrint, PrintHost, PrusaHost, PrusaService,
    Repetier, Result, http,
};

pub fn from_config(config: &DynamicConfig, language: &str) -> Result<Box<dyn PrintHost>> {
    let option = |key| config.get(key).and_then(|opt| opt.get_int().ok());
    let string = |key| config.string(key).unwrap_or_default().to_string();
    let connection = Connection {
        host: string("print_host"),
        api_key: string("printhost_apikey"),
        ca_file: config.string("printhost_cafile").filter(|s| !s.is_empty()).map(Into::into),
        timeout: None,
    };
    let fff =
        option("printer_technology").unwrap_or(PrinterTechnology::Fff.to_i32()) == PrinterTechnology::Fff.to_i32();
    let host = option("host_type").unwrap_or(PrintHostType::OctoPrint.to_i32());
    let kind = PrintHostType::from_i32(host);
    if !fff || matches!(kind, Some(PrintHostType::PrusaLink | PrintHostType::PrusaConnect)) {
        if option("printhost_authorization_type") == Some(AuthorizationType::UserPassword.to_i32()) {
            return Err(http::error("HTTP Digest authentication is not supported."));
        }
        let service = if !fff {
            PrusaService::Sl1
        } else if kind == Some(PrintHostType::PrusaConnect) {
            PrusaService::Connect
        } else {
            PrusaService::Link
        };
        return Ok(Box::new(PrusaHost { connection, service, language: language.into() }));
    }

    Ok(match kind {
        Some(PrintHostType::OctoPrint) => Box::new(OctoPrint(connection)),
        Some(PrintHostType::Moonraker) => Box::new(Moonraker(connection)),
        Some(PrintHostType::Duet) => Box::new(Duet(connection)),
        Some(PrintHostType::FlashAir) => Box::new(FlashAir(connection)),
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
