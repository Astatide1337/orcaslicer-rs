//! Native counterparts of the local homepage, ProjectPanel and MultiMachinePage.
use super::*;
use std::{collections::BTreeMap, io::Read};
mod project;

#[derive(Default, Clone)]
pub(crate) struct Details {
    fields: BTreeMap<String, String>,
    changes: BTreeMap<String, Option<Arc<[u8]>>>,
}
#[derive(Default)]
pub(super) struct Pages {
    pub selected: Option<&'static str>,
    pub multi: bool,
    pub(crate) section: usize,
    pub(super) covers: HashMap<PathBuf, Option<TextureHandle>>,
    preview: Option<(String, TextureHandle)>,
    opened: Vec<tempfile::NamedTempFile>,
}

fn picture(ctx: &Context, bytes: &[u8]) -> Result<TextureHandle, String> {
    let mut reader =
        image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?.thumbnail(1024, 1024).into_rgba8();
    Ok(ctx.load_texture(
        "project picture",
        ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img),
        TextureOptions::LINEAR,
    ))
}
fn cover(ctx: &Context, path: &Path) -> Option<TextureHandle> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
    for key in [
        "Auxiliaries/.thumbnails/thumbnail_3mf.png",
        "Auxiliaries/.thumbnails/thumbnail_middle.png",
        "Metadata/plate_1.png",
        "Metadata/plate_1_small.png",
    ] {
        if let Ok(file) = zip.by_name(key) {
            let mut bytes = Vec::new();
            file.take(16 * 1024 * 1024).read_to_end(&mut bytes).ok()?;
            if let Ok(image) = picture(ctx, &bytes) {
                return Some(image);
            }
        }
    }
    None
}
pub(crate) fn open_path(path: &Path) -> Result<(), String> {
    let absolute = crate::files::absolute(path).map_err(|e| e.to_string())?;
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(program).arg(absolute).spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
impl App {
    pub(super) fn homepage(&mut self, ui: &mut Ui) {
        SidePanel::left("Home links").resizable(false).exact_width(155.).show_inside(ui, |ui| {
            ui.heading("OrcaSlicer");
            ui.add_space(20.);
            ui.strong(self.tr("Recent"));
            ui.separator();
            self.cloud_menu(ui);
            ui.hyperlink_to("OrcaCloud", "https://cloud.orcaslicer.com");
            ui.hyperlink_to("Wiki", "https://orcaslicer.com/wiki");
        });
        let recent: Vec<_> = self.desktop.recent().into_iter().map(PathBuf::from).collect();
        let mut clear = false;
        let mut remove = None;
        ui.horizontal(|ui| {
            for (id, label) in [("new_project", "New Project"), ("open_project", "Open Project")] {
                if ui.add_sized([185., 65.], Button::new(RichText::new(self.tr(label)).size(18.))).clicked() {
                    self.action(id, ui.ctx());
                }
            }
        });
        ui.add_space(20.);
        ui.horizontal(|ui| {
            ui.heading(self.tr("Recently opened"));
            if !recent.is_empty() {
                clear = ui.button(self.tr("Clear all")).clicked();
            }
        });
        ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for path in recent {
                    let tex = self.pages.covers.entry(path.clone()).or_insert_with(|| cover(ui.ctx(), &path));
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let button = Button::opt_image_and_text(
                        tex.as_ref().map(|t| Image::new(t).fit_to_exact_size(vec2(86., 86.))),
                        Some(name.into()),
                    )
                    .wrap();
                    let r = ui.add_sized([220., 108.], button).on_hover_text(path.display().to_string());
                    if r.clicked() {
                        self.request(files::Next::Open(path.clone()), ui.ctx());
                    }
                    r.context_menu(|ui| {
                        if ui.button(self.tr("Remove")).clicked() {
                            remove = Some(path.clone());
                            ui.close();
                        }
                        if ui.button(self.tr("Open Containing Folder")).clicked() {
                            if let Some(parent) = path.parent()
                                && let Err(e) = open_path(parent)
                            {
                                self.message = e;
                            }
                            ui.close();
                        }
                    });
                }
            });
        });
        if clear || remove.is_some() {
            self.pages.covers.retain(|path, _| !clear && Some(path) != remove.as_ref());
            if let Err(e) = self.desktop.forget(remove.as_deref()) {
                self.message = e.to_string();
            }
        }
    }
    pub(super) fn multiple(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (i, name) in ["Device", "Task Sending", "Task Sent"].iter().enumerate() {
                ui.selectable_value(&mut self.pages.section, i, self.cat.tr(name));
            }
        });
        ui.separator();
        if self.monitor.is_some() {
            self.fleet_page(ui, self.pages.section);
        }
        if self.pages.section == 0 {
            if let Some(bundle) = &self.settings.bundle {
                for (name, printer) in bundle.physical_printers.printers() {
                    ui.label(format!(
                        "{}    {}",
                        name,
                        printer.preset_names.iter().cloned().collect::<Vec<_>>().join(", ")
                    ));
                }
            }
            self.printer_buttons(ui);
        } else {
            self.printers.tasks(ui, self.pages.section == 2);
        }
    }
}
