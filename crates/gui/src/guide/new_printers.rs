//! "Check for new printers" of the printer selection (`PresetUpdater::check_new_vendors`).
use crate::controls::{self, Modal};
use crate::desktop::Desktop;
use eframe::egui::*;
use orca_cloud::{VendorOffer, VendorUpdater};
use orca_config::{SubstitutionContext, SubstitutionRule};
use orca_i18n::Language;
use orca_presets::{vendor_names, vendor_version};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};

type Offers = BTreeMap<String, VendorOffer>;
type Installed = (Vec<String>, Vec<String>);

#[derive(Default)]
pub(super) enum Check {
    #[default]
    Idle,
    Asking(Receiver<Result<Offers, String>>),
    Offered(Offers),
    Installing(Receiver<Installed>),
    /// The answer: whether it is an error, its caption and its text.
    Notice(bool, String, String),
}
/// What the page has to do after a frame.
pub(super) enum Step {
    Nothing,
    /// The program's own printers list has to be read again.
    Reload,
}

/// Every vendor that is shipped or installed, with the version that is installed.
fn versions(system: &Path, shipped: &Path) -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    for root in [system, shipped] {
        for id in vendor_names(root).unwrap_or_default() {
            let version = vendor_version(system, &id)
                .map_or_else(|| "0.0.0".into(), |[major, minor, patch]| format!("{major:02}.{minor:02}.{patch:02}"));
            all.insert(id, version);
        }
    }
    all
}
fn install(endpoint: &str, system: &Path, offers: Offers) -> Installed {
    let (mut done, mut failed) = (vec![], vec![]);
    let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
    for (vendor, offer) in offers {
        let result =
            VendorUpdater::new(endpoint).and_then(|updater| updater.install(system, &vendor, &offer, &mut context));
        if result.is_ok() { &mut done } else { &mut failed }.push(vendor);
    }
    (done, failed)
}

impl Check {
    pub(super) fn busy(&self) -> bool {
        matches!(self, Self::Asking(_) | Self::Installing(_))
    }
    pub(super) fn start(&mut self, ctx: &Context, desktop: &Desktop, system: PathBuf, shipped: PathBuf) {
        let endpoint = crate::vendor_updates::endpoint(desktop);
        let (send, recv) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let installed = versions(&system, &shipped);
            let offers = VendorUpdater::new(&endpoint)
                .and_then(|updater| updater.check_new(&installed, env!("CARGO_PKG_VERSION")));
            _ = send.send(offers.map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        *self = Self::Asking(recv);
    }
    fn begin(&mut self, ctx: &Context, desktop: &Desktop, system: PathBuf, offers: Offers) {
        let endpoint = crate::vendor_updates::endpoint(desktop);
        let (send, recv) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            _ = send.send(install(&endpoint, &system, offers));
            ctx.request_repaint();
        });
        *self = Self::Installing(recv);
    }
    /// Takes over what the threads send and draws the question and the answer.
    pub(super) fn show(
        &mut self,
        ctx: &Context,
        cat: &Language,
        desktop: &Desktop,
        system: &Path,
        notices: &mut Vec<String>,
    ) -> Step {
        let tr = |text: &str| cat.tr(text).to_owned();
        let none = || Self::Notice(false, tr("Information"), tr("No new printers found."));
        let broken = || Self::Notice(true, tr("Error"), tr("Failed to check for new printers."));
        match self {
            Self::Asking(recv) => match recv.try_recv() {
                Ok(Ok(offers)) if offers.is_empty() => *self = none(),
                Ok(Ok(offers)) => *self = Self::Offered(offers),
                Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => *self = broken(),
                Err(mpsc::TryRecvError::Empty) => {}
            },
            Self::Installing(recv) => match recv.try_recv() {
                Ok((done, failed)) => {
                    if !failed.is_empty() {
                        let n = u32::try_from(failed.len()).unwrap_or(u32::MAX);
                        let text = cat.plural(
                            "Failed to download vendor profile: %1%",
                            "Failed to download vendor profiles: %1%",
                            n,
                        );
                        notices.push(text.replace("%1%", &failed.join(", ")));
                    }
                    *self = if done.is_empty() {
                        none()
                    } else {
                        let text = tr("New printer vendors installed: %s").replace("%s", &done.join(", "));
                        Self::Notice(false, tr("New printers found"), text)
                    };
                    return Step::Reload;
                }
                Err(mpsc::TryRecvError::Disconnected) => *self = broken(),
                Err(mpsc::TryRecvError::Empty) => {}
            },
            _ => {}
        }
        match self {
            Self::Offered(offers) => {
                let mut answer = None;
                Modal::new(Id::new("new vendors")).show(ctx, |ui| {
                    controls::title(ui, tr("Configuration update"));
                    ui.set_width(380.);
                    ui.label(tr("A new configuration package is available. Do you want to install it?"));
                    ui.add_space(8.);
                    ScrollArea::vertical().max_height(220.).show(ui, |ui| {
                        for (vendor, offer) in offers.iter() {
                            ui.strong(format!("{vendor} {}", offer.vendor_version));
                            if !offer.changelog.is_empty() {
                                ui.label(&offer.changelog);
                            }
                        }
                    });
                    controls::answers(ui, |ui| {
                        if controls::main(ui, true, tr("OK")).clicked() {
                            answer = Some(true);
                        }
                        if controls::other(ui, true, tr("Cancel")).clicked() {
                            answer = Some(false);
                        }
                    });
                });
                match answer {
                    Some(true) => {
                        let offers = std::mem::take(offers);
                        let n = u32::try_from(offers.len()).unwrap_or(u32::MAX);
                        let text = cat.plural(
                            "Downloading new vendor profile: %1%...",
                            "Downloading new vendor profiles: %1%...",
                            n,
                        );
                        let names: Vec<_> = offers.keys().map(String::as_str).collect();
                        notices.push(text.replace("%1%", &names.join(", ")));
                        self.begin(ctx, desktop, system.to_owned(), offers);
                    }
                    Some(false) => {
                        let text = tr("New printer vendors were found, but installation was cancelled.");
                        *self = Self::Notice(false, tr("Information"), text);
                    }
                    None => {}
                }
            }
            Self::Notice(error, caption, text) => {
                let mut close = false;
                Modal::new(Id::new("new vendors")).show(ctx, |ui| {
                    controls::title(ui, caption.as_str());
                    ui.set_width(380.);
                    if *error {
                        ui.colored_label(ui.visuals().error_fg_color, text.as_str());
                    } else {
                        ui.label(text.as_str());
                    }
                    controls::answers(ui, |ui| close = controls::main(ui, true, tr("OK")).clicked());
                });
                if close {
                    *self = Self::Idle;
                }
            }
            _ => {}
        }
        Step::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, Read, Write},
        net::TcpListener,
        time::{Duration, Instant},
    };

    #[test]
    fn a_check_without_an_offer_says_that_nothing_is_new() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/profile", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(&mut peer);
            let (mut line, mut length) = (String::new(), 0);
            let first = {
                reader.read_line(&mut line).unwrap();
                line.clone()
            };
            while line != "\r\n" {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
            first
        });
        let dir = tempfile::tempdir().unwrap();
        let mut desktop = Desktop::default();
        desktop.config.settings["app"]["orca_updater_url"] = url.into();
        let (ctx, mut check, mut notices) = (Context::default(), Check::Idle, vec![]);
        check.start(&ctx, &desktop, dir.path().into(), dir.path().into());
        assert!(check.busy());
        let cat = Language::load(dir.path(), "en").unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while check.busy() && Instant::now() < until {
            _ = ctx.run(Default::default(), |ctx| {
                _ = check.show(ctx, &cat, &desktop, dir.path(), &mut notices);
            });
        }
        assert!(matches!(&check, Check::Notice(false, _, text) if text == "No new printers found."));
        assert!(server.join().unwrap().starts_with("POST /profile/new?orcaslicer_version="));
        assert!(notices.is_empty());
    }
}
