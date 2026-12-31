//! Desktop dispatch from GUI_App.cpp, Tab.cpp and UpdateDialogs.cpp.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::mpsc::{self, Receiver},
};

use crate::controls::Modal;
use eframe::egui::*;
use orca_cloud::{StagedVendor, VendorOffer, VendorUpdater};
use orca_config::{SubstitutionContext, SubstitutionRule};
use orca_presets::Kind;

use crate::{App, desktop::Desktop};

const LIBRARY: &str = "OrcaFilamentLibrary";
const UPDATE_URL: &str = "https://check-version.orcaslicer.com/profile";

struct Update {
    offer: VendorOffer,
    files: StagedVendor,
}

type Checked = Result<Option<Update>, String>;
type Installed = Vec<(String, String, Result<(), String>)>;

#[derive(Default)]
pub(super) struct Updates {
    checked: BTreeSet<String>,
    requests: BTreeMap<String, Receiver<Checked>>,
    pending: BTreeMap<String, Update>,
    installing: Option<Receiver<Installed>>,
    startup: bool,
    pub(super) dialog: bool,
    incompatible: bool,
}

/// `profile_update_url`
pub(crate) fn endpoint(desktop: &Desktop) -> String {
    if let Ok(url) = std::env::var("ORCA_PROFILE_UPDATE_URL") {
        return url;
    }
    let configured = desktop.text("orca_updater_url");
    if configured.is_empty() { UPDATE_URL } else { configured }.to_owned()
}

impl Updates {
    fn check(&mut self, ctx: &Context, root: &Path, endpoint: &str, vendor: &str, version: &str) {
        if !self.checked.insert(vendor.into()) {
            return;
        }
        let (send, recv) = mpsc::channel();
        self.requests.insert(vendor.into(), recv);
        let (ctx, root, endpoint, vendor, version) =
            (ctx.clone(), root.to_owned(), endpoint.to_owned(), vendor.to_owned(), version.to_owned());
        std::thread::spawn(move || {
            let check = || -> orca_presets::Result<Option<Update>> {
                let updater = VendorUpdater::new(&endpoint)?;
                let Some(offer) = updater.check(&vendor, env!("CARGO_PKG_VERSION"), &version)? else { return Ok(None) };
                let mut substitutions = SubstitutionContext::new(SubstitutionRule::Disable);
                let files = updater.stage(&root, &vendor, &offer, &mut substitutions)?;
                Ok(Some(Update { offer, files }))
            };
            let _ = send.send(check().map_err(|error| error.to_string()));
            ctx.request_repaint();
        });
    }

    fn install(&mut self, ctx: &Context, root: &Path) {
        let pending = std::mem::take(&mut self.pending);
        let (send, recv) = mpsc::channel();
        self.installing = Some(recv);
        let (ctx, root) = (ctx.clone(), root.to_owned());
        std::thread::spawn(move || {
            let mut substitutions = SubstitutionContext::new(SubstitutionRule::Disable);
            let installed = pending
                .into_iter()
                .map(|(vendor, update)| {
                    let result = update.files.install(&root, &mut substitutions).map_err(|error| error.to_string());
                    (vendor, update.offer.vendor_version, result)
                })
                .collect();
            let _ = send.send(installed);
            ctx.request_repaint();
        });
    }
}

impl App {
    pub(super) fn edited_presets(&self) -> bool {
        self.settings
            .bundle
            .as_ref()
            .is_some_and(|bundle| Kind::ALL.into_iter().any(|kind| bundle.collection(kind).current_is_dirty()))
    }

    pub(super) fn vendor_update_tick(&mut self, ctx: &Context) {
        let Some(data) = self.settings.profiles.data.clone() else { return };
        let root = data.join("system");
        // Edits made while the package installs stay until they are saved; then the presets reload.
        if let Some(recv) = &self.vendor_updates.installing
            && !self.edited_presets()
            && let Ok(installed) = recv.try_recv()
        {
            self.vendor_updates.installing = None;
            if self.vendor_updates.pending.is_empty() {
                self.notices.clear_vendor_update();
            }
            if installed.iter().any(|(_, _, result)| result.is_ok()) {
                let reload = self.reload_installed_presets(&data);
                if let Err(error) = reload {
                    // Also reports unreadable user presets, which say nothing about the package.
                    self.desktop.log(&error.to_string());
                }
            }
            for (vendor, version, result) in installed {
                match result {
                    Ok(()) if !self.vendor_updates.incompatible => {
                        self.notices.regular(
                            self.tr("Configuration package: %1% updated to %2%")
                                .replace("%1%", &vendor)
                                .replace("%2%", &version),
                        );
                    }
                    Err(error) => {
                        self.desktop.log(&error);
                        self.vendor_updates.incompatible = true;
                    }
                    _ => {}
                }
            }
        }

        if self.desktop.flag("stealth_mode") {
            self.notices.clear_vendor_update();
            self.vendor_updates.pending.clear();
            self.vendor_updates.requests.clear();
            self.vendor_updates.dialog = false;
            return;
        }
        if env!("CARGO_PKG_VERSION").to_ascii_lowercase().contains("dev") || self.settings.profiles.wizard.is_some() {
            return;
        }
        if let Some(bundle) = &self.settings.bundle {
            let endpoint = &endpoint(&self.desktop);
            let printer_vendor = bundle.printers.edited.as_ref().and_then(|preset| preset.vendor.as_deref());
            let library = (!self.vendor_updates.startup).then_some(LIBRARY);
            self.vendor_updates.startup = true;
            for vendor in printer_vendor.into_iter().chain(library) {
                if let Some(profile) = bundle.vendors.get(vendor) {
                    self.vendor_updates.check(ctx, &root, endpoint, vendor, &profile.version);
                }
            }
        }

        let mut ready = Vec::new();
        self.vendor_updates.requests.retain(|vendor, recv| match recv.try_recv() {
            Ok(value) => {
                ready.push((vendor.clone(), value));
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => false,
            Err(mpsc::TryRecvError::Empty) => true,
        });
        let mut available = false;
        for (vendor, result) in ready {
            match result {
                Ok(Some(update)) => {
                    self.vendor_updates.pending.insert(vendor, update);
                    available = true;
                }
                Err(error) => self.desktop.log(&error),
                Ok(None) => {}
            }
        }
        let force = self.vendor_updates.pending.values().any(|update| update.files.forced);
        if force && !self.edited_presets() && self.vendor_updates.installing.is_none() {
            self.vendor_updates.dialog = false;
            self.vendor_updates.install(ctx, &root);
        } else if available {
            self.notices.vendor_update();
        }
    }

    pub(super) fn reload_installed_presets(&mut self, data: &Path) -> orca_presets::Result<()> {
        let mut scene = self.editor.scene.clone();
        // Warnings come after the presets that could be read are in place.
        let restored = self.settings.restore(data, &self.desktop.config, &mut scene);
        self.refresh_profiles()?;
        restored
    }

    pub(super) fn vendor_update_dialog(&mut self, ctx: &Context) {
        if self.vendor_updates.incompatible {
            let result = Modal::new(Id::new("incompatible vendor configuration")).show(ctx, |ui| {
                crate::controls::title(ui, self.tr("Configuration incompatible"));
                ui.label(self.tr("the configuration package is incompatible with the current application."));
                ui.button(self.tr("OK")).clicked()
            });
            self.vendor_updates.incompatible = !result.inner && !result.should_close();
        } else if self.vendor_updates.dialog && !self.vendor_updates.pending.is_empty() {
            let dirty = self.edited_presets();
            let response = Modal::new(Id::new("vendor configuration update")).show(ctx, |ui| {
                ui.set_width(560.);
                crate::controls::title(ui, self.tr("Configuration update"));
                ui.label(self.tr("A new configuration package is available. Do you want to install it?"));
                ScrollArea::vertical().max_height(430.).show(ui, |ui| {
                    ui.set_min_height(160.);
                    for (vendor, update) in &self.vendor_updates.pending {
                        ui.strong(format!("{vendor}   {}", update.offer.vendor_version));
                        if !update.files.description.is_empty() {
                            ui.label(format!("{} {}", self.tr("Description:"), update.files.description));
                        }
                        ui.label(&update.offer.changelog);
                    }
                });
                if dirty {
                    ui.label(self.tr("Please check any unsaved changes before updating the configuration."));
                }
                crate::controls::answers(ui, |ui| {
                    let ok = ui
                        .add_enabled(!dirty && self.vendor_updates.installing.is_none(), Button::new(self.tr("OK")))
                        .clicked();
                    (ok, crate::controls::main(ui, true, self.tr("Cancel")).clicked())
                })
            });
            if response.inner.0
                && let Some(data) = &self.settings.profiles.data
            {
                self.vendor_updates.install(ctx, &data.join("system"));
            }
            if response.inner.0 || response.inner.1 || response.should_close() {
                self.vendor_updates.dialog = false;
            }
        }
    }
}
