//! SelectMachinePop.cpp. Session identities come from the caller's LAN discovery.
use super::*;

const PICKER: &str = "LAN printer selection";

pub(super) fn button(ui: &mut Ui, cat: &Language) {
    if ui.button(cat.tr("Select Printer")).clicked() {
        ui.data_mut(|data| data.insert_temp(Id::new(PICKER), String::new()));
    }
}

impl App {
    pub(super) fn lan_picker(&mut self, ui: &mut Ui) {
        let id = Id::new(PICKER);
        let Some(mut search) = ui.data_mut(|data| data.get_temp::<String>(id)) else { return };
        let mut open = true;
        let mut select = None;
        Window::new(self.cat.tr("Select Printer")).collapsible(false).open(&mut open).show(ui.ctx(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut search).hint_text(self.cat.tr("Search")));
            let query = search.trim().to_lowercase();
            ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                if let Some(current) = &self.monitor {
                    ui.strong(&current.link.printer.dev_name);
                }
                for (i, monitor) in self.fleet.others.iter().enumerate() {
                    let printer = &monitor.link.printer;
                    if !printer.dev_name.to_lowercase().contains(&query) && !printer.dev_ip.contains(&query) {
                        continue;
                    }
                    let status = if monitor.disconnected { "Printer offline" } else { "LAN" };
                    let label = format!("{} · {}", printer.dev_name, self.cat.tr(status));
                    if ui.add_enabled(!monitor.disconnected, Button::new(label)).clicked() {
                        select = Some(i);
                    }
                }
            });
        });
        if let Some(i) = select {
            if let Some(current) = &mut self.monitor {
                std::mem::swap(current, &mut self.fleet.others[i]);
            }
            open = false;
        }
        ui.data_mut(|data| {
            if open {
                data.insert_temp(id, search);
            } else {
                data.remove::<String>(id);
            }
        });
    }
}
