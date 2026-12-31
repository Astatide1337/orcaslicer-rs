//! SelectMachinePop.cpp and ConnectPrinter.cpp.
use super::*;
use std::net::Ipv4Addr;

const PICKER: &str = "LAN printer selection";

pub(super) fn button(ui: &mut Ui, cat: &Language) {
    if ui.button(cat.tr("Select Printer")).clicked() {
        ui.data_mut(|data| data.insert_temp(Id::new(PICKER), String::new()));
    }
}

#[derive(Default)]
pub(crate) struct Bambu {
    listener: Option<lan::DiscoveryListener>,
    found: std::collections::BTreeMap<String, (Discovery, std::time::Instant)>,
    saved: Vec<lan::Printer>,
    draft: Option<Draft>,
    message: String,
}

#[derive(Default)]
struct Draft {
    name: String,
    model: String,
    ip: String,
    serial: String,
    code: String,
}

impl From<&lan::Printer> for Draft {
    fn from(printer: &lan::Printer) -> Self {
        Self {
            name: printer.name.clone(),
            model: printer.model.clone(),
            ip: printer.ip.to_string(),
            serial: printer.serial.clone(),
            code: printer.code.clone(),
        }
    }
}

impl App {
    pub(super) fn lan_picker(&mut self, ui: &mut Ui) {
        let id = Id::new(PICKER);
        let Some(mut search) = ui.data_mut(|data| data.get_temp::<String>(id)) else { return };
        let dir = self.desktop.path.as_deref().and_then(Path::parent).map(|dir| dir.join("bambu-lan"));
        let bambu = &mut self.bambu;
        let listener = bambu.listener.get_or_insert_with(|| {
            bambu.saved = dir.as_deref().map_or_else(Vec::new, lan::Printer::saved);
            lan::discover(Ipv4Addr::UNSPECIFIED, lan::DISCOVERY_PORTS)
        });
        for result in listener.reports.try_iter().take(64) {
            match result {
                Ok(printer) => {
                    bambu.found.insert(printer.dev_id.clone(), (printer, std::time::Instant::now()));
                }
                Err(message) => bambu.message = message,
            }
        }
        bambu.found.retain(|_, (_, seen)| seen.elapsed().as_secs() < 120);
        let mut open = true;
        let mut select = None;
        let mut connect = None;
        Window::new(self.cat.tr("Select Printer")).collapsible(false).open(&mut open).show(ui.ctx(), |ui| {
            ui.add(TextEdit::singleline(&mut search).hint_text(self.cat.tr("Search")));
            let query = search.trim().to_lowercase();
            let visible = |name: &str, ip: &str| name.to_lowercase().contains(&query) || ip.contains(&query);
            ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                if let Some(current) = &self.monitor {
                    ui.strong(&current.link.printer.dev_name);
                }
                for (i, monitor) in self.fleet.others.iter().enumerate() {
                    let printer = &monitor.link.printer;
                    if visible(&printer.dev_name, &printer.dev_ip) {
                        let status = if monitor.live { "LAN" } else { "Printer offline" };
                        let label = format!("{} · {}", printer.dev_name, self.cat.tr(status));
                        if ui.button(label).clicked() {
                            select = Some(i);
                        }
                    }
                }
                for (printer, _) in bambu.found.values() {
                    if visible(&printer.dev_name, &printer.dev_ip)
                        && ui.button(format!("{} · {}", printer.dev_name, printer.dev_ip)).clicked()
                    {
                        let saved = bambu.saved.iter().find(|saved| saved.serial == printer.dev_id);
                        bambu.draft = Some(Draft {
                            name: printer.dev_name.clone(),
                            ip: printer.dev_ip.clone(),
                            serial: printer.dev_id.clone(),
                            model: printer.dev_type.clone(),
                            code: saved.map_or_else(String::new, |saved| saved.code.clone()),
                        });
                    }
                }
                for printer in &bambu.saved {
                    if visible(&printer.name, &printer.ip.to_string())
                        && ui.button(format!("{} · Saved", printer.name)).clicked()
                    {
                        bambu.draft = Some(Draft::from(printer));
                    }
                }
            });
            if ui.button(self.cat.tr("Add printer by IP")).clicked() {
                bambu.draft = Some(Draft {
                    model: self
                        .editor
                        .scene
                        .config
                        .string("printer_model")
                        .and_then(|name| {
                            self.settings
                                .bundle
                                .as_ref()?
                                .vendors
                                .values()
                                .flat_map(|v| v.models.values())
                                .find(|model| model.name == name)
                                .map(|model| model.model_id.clone())
                        })
                        .unwrap_or_default(),
                    ..Default::default()
                });
                bambu.message.clear();
            }
            if let Some(draft) = &mut bambu.draft {
                ui.label(self.cat.tr("Use the serial number and LAN access code shown on the printer."));
                ui.label(self.cat.tr("The first connection trusts the certificate of the printer at this address."));
                Grid::new("LAN printer fields").show(ui, |ui| {
                    for (label, value) in [
                        ("IP address", &mut draft.ip),
                        ("Serial number", &mut draft.serial),
                        ("Access code", &mut draft.code),
                    ] {
                        ui.label(self.cat.tr(label));
                        ui.add_sized([190., 18.], TextEdit::singleline(value).password(label == "Access code"));
                        ui.end_row();
                    }
                });
                if ui.button(self.cat.tr("Connect")).clicked() {
                    match (draft.ip.trim().parse(), &dir) {
                        (Ok(ip), Some(dir)) => {
                            let serial = draft.serial.trim().to_owned();
                            let printer = lan::Printer {
                                name: if draft.name.is_empty() {
                                    format!("Bambu {serial}")
                                } else {
                                    draft.name.clone()
                                },
                                serial,
                                ip,
                                model: draft.model.clone(),
                                code: draft.code.trim().into(),
                            };
                            match LanSession::native(printer, dir.clone()) {
                                Ok(session) => connect = Some(session),
                                Err(message) => bambu.message = message,
                            }
                        }
                        (Err(_), _) => bambu.message = "Enter a valid printer IP address.".into(),
                        (_, None) => bambu.message = "No application data directory for saving the LAN printer.".into(),
                    }
                }
            }
            if !bambu.message.is_empty() {
                ui.label(&bambu.message);
            }
        });
        if let Some(i) = select {
            if let Some(current) = &mut self.monitor {
                std::mem::swap(current, &mut self.fleet.others[i]);
            }
            open = false;
        }
        if let Some(session) = connect {
            let serial = session.printer.dev_id.clone();
            self.fleet.others.retain(|monitor| monitor.link.printer.dev_id != serial);
            if let Some(old) = self.monitor.replace(Monitor::new(session, &self.root))
                && old.link.printer.dev_id != serial
            {
                self.fleet.others.push(old);
            }
            open = false;
        }
        if open {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
        ui.data_mut(|data| {
            if open {
                data.insert_temp(id, search);
            } else {
                data.remove::<String>(id);
                *bambu = Bambu::default();
            }
        });
    }
}
