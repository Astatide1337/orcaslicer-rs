//! Native counterparts of the local homepage, ProjectPanel and MultiMachinePage.
use super::*;
use crate::look::{self, Look, TEAL};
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
enum HomeButton {
    Regular,
    Confirm,
    Alert,
}

fn home_button(ui: &mut Ui, label: &str, on: bool, style: HomeButton, width: f32) -> Response {
    let look = Look::of(ui);
    let remove = matches!(style, HomeButton::Alert);
    let font = FontId::proportional(13.);
    let galley = ui.painter().layout_no_wrap(label.into(), font, look.text);
    let width = if remove { width } else { width.max(galley.size().x + 22.) };
    let (rect, _) = ui.allocate_exact_size(vec2(width, 24.), Sense::hover());
    let id = ui.make_persistent_id(label);
    let r = ui.interact(rect, id, if on { Sense::click() } else { Sense::hover() });
    let active = r.hovered() || r.has_focus();
    let (fill, text) = match (style, on, active) {
        (_, false, _) => (look.home_button(), look.home_disabled()),
        (HomeButton::Confirm, _, false) => (look.home_accent(), Color32::WHITE),
        (HomeButton::Confirm, _, true) => (look.home_accent_hover(), Color32::WHITE),
        (HomeButton::Alert, _, true) => (look.home_alert(), Color32::WHITE),
        (_, _, true) => (look.home_button_hover(), look.text),
        _ => (look.home_button(), look.text),
    };
    ui.painter().rect_filled(rect, 12., fill);
    ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2., galley, text);
    if !remove {
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, label));
    }
    r
}

impl App {
    pub(super) fn homepage(&mut self, ui: &mut Ui) {
        let look = Look::of(ui);
        let frame = Frame::NONE.fill(look.home_surface());
        let providers = self.desktop.text("cloud_providers");
        if !self.desktop.flag("hide_login_side_panel")
            && (providers.is_empty() || providers.split(';').any(|p| p == "orca"))
        {
            SidePanel::left("Home links").resizable(false).exact_width(221.).frame(frame).show_inside(ui, |ui| {
                self.home_navigation(ui, look);
            });
        }
        let recent: Vec<_> = self.desktop.recent().into_iter().map(PathBuf::from).collect();
        let mut clear = false;
        let mut remove = None;
        frame.inner_margin(Margin::symmetric(40, 0)).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.spacing_mut().item_spacing = vec2(16., 0.);
            ui.add_space(33.);
            ui.horizontal(|ui| {
                let width = ((ui.available_width() - 16.) / 2.).clamp(100., 277.);
                for (id, title, description, asset) in [
                    ("new_project", "New Project", "Create new project", "i4.png"),
                    ("open_project", "Open Project", "3mf", "i5.png"),
                ] {
                    self.home_project_button(ui, width, (id, title, description, asset), look);
                }
            });
            ui.add_space(35.);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 36.;
                ui.allocate_ui_with_layout(vec2(0., 46.), Layout::left_to_right(Align::Center), |ui| {
                    ui.label(RichText::new(self.tr("Recently opened")).font(look::bold(ui, 16.)).color(look.text));
                });
                if !recent.is_empty() {
                    clear = home_button(ui, &self.tr("Clear all"), true, HomeButton::Regular, 58.).clicked();
                }
            });
            ui.add_space(14.);
            let fallback = self.home_image(ui.ctx(), "d.png");
            ScrollArea::vertical().show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(16., 16.);
                ui.horizontal_wrapped(|ui| {
                    for path in &recent {
                        if self.home_recent(ui, path, fallback.as_ref(), look) {
                            remove = Some(path.clone());
                        }
                    }
                });
            });
        });
        if clear || remove.is_some() {
            self.pages.covers.retain(|path, _| !clear && Some(path) != remove.as_ref());
            if let Err(e) = self.desktop.forget(remove.as_deref()) {
                self.message = e.to_string();
            }
        }
    }
    fn home_image(&mut self, ctx: &Context, name: &str) -> Option<TextureHandle> {
        let path = self.root.join("web/homepage/img").join(name);
        self.thumbnails.entry(path.clone()).or_insert_with(|| guide::pages::picture(ctx, &path)).clone()
    }
    fn home_navigation(&mut self, ui: &mut Ui, look: Look) {
        let cloud = !self.desktop.flag("stealth_mode");
        let area = ui.max_rect();
        ui.painter().vline(area.right() - 0.5, area.y_range(), Stroke::new(1., look.line));
        ui.spacing_mut().item_spacing.y = 0.;
        ui.add_space(10.);
        let (row, _) = ui.allocate_exact_size(vec2(220., 52.), Sense::hover());
        let account = row.shrink2(vec2(8., 0.));
        let name = self.cloud_name().filter(|_| cloud);
        let login = self.tr("Login");
        let r = ui.interact(
            account,
            Id::new("Home Orca Cloud account"),
            if cloud { Sense::click() } else { Sense::hover() },
        );
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, cloud, name.as_ref().unwrap_or(&login)));
        if r.hovered() && cloud {
            ui.painter().rect_filled(account, 8., look.home_button_hover());
        }
        if r.has_focus() {
            ui.painter().rect_stroke(account, 8., Stroke::new(2., TEAL), StrokeKind::Inside);
        }
        let avatar = row.left_center() + vec2(36., 0.);
        let (avatar_bg, glyph) = look.home_avatar();
        ui.painter().circle_filled(avatar, 18., avatar_bg);
        ui.painter().circle_filled(avatar - vec2(0., 4.5), 6.3, glyph);
        ui.painter().add(Shape::convex_polygon(
            [vec2(-12., 14.), vec2(-9., 7.), vec2(-4., 3.), vec2(4., 3.), vec2(9., 7.), vec2(12., 14.)]
                .map(|d| avatar + d)
                .to_vec(),
            glyph,
            Stroke::NONE,
        ));
        ui.painter().text(
            row.left_center() + vec2(62., 0.),
            Align2::LEFT_CENTER,
            name.as_deref().unwrap_or("Orca Cloud"),
            FontId::proportional(15.),
            look.home_label(),
        );
        if cloud && name.is_none() {
            ui.painter().text(
                row.right_center() - vec2(18., 0.),
                Align2::RIGHT_CENTER,
                &login,
                look::bold(ui, 12.),
                TEAL,
            );
        }
        self.cloud_menu(&r);
        ui.add_space(10.);
        let (line, _) = ui.allocate_exact_size(vec2(220., 1.), Sense::hover());
        ui.painter().hline(line.x_range(), line.center().y, Stroke::new(1., look.line));
        ui.add_space(30.);
        for (label, url, outbound) in [
            ("Recent", "", false),
            ("OrcaCloud", "https://cloud.orcaslicer.com", false),
            ("Wiki", "https://orcaslicer.com/wiki", true),
        ] {
            let word = self.tr(label);
            let current = url.is_empty();
            let enabled = label != "OrcaCloud" || cloud;
            let (row, r) =
                ui.allocate_exact_size(vec2(220., 46.), if enabled { Sense::click() } else { Sense::hover() });
            r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, enabled, current, &word));
            if current {
                ui.painter().rect_filled(row, 0., look.home_selected());
            }
            if enabled && (r.hovered() || r.has_focus()) {
                ui.painter().rect_stroke(row, 0., Stroke::new(1., look.home_accent()), StrokeKind::Inside);
            }
            let colour = if current {
                look.text
            } else if enabled {
                look.home_label()
            } else {
                look.home_disabled()
            };
            let font = if current { look::bold(ui, 16.) } else { FontId::proportional(16.) };
            ui.painter().text(row.left_center() + vec2(19., 0.), Align2::LEFT_CENTER, word, font, colour);
            let icon = row.right_center() - vec2(19., 0.);
            if outbound {
                ui.painter().rect_stroke(
                    Rect::from_center_size(icon, vec2(9., 9.)).translate(vec2(-1., 1.)),
                    1.,
                    Stroke::new(1., colour),
                    StrokeKind::Inside,
                );
                ui.painter().arrow(icon - vec2(2., -2.), vec2(7., -7.), Stroke::new(1., colour));
            } else {
                ui.painter().add(Shape::line(
                    [vec2(-2., -5.), vec2(2., 0.), vec2(-2., 5.)].map(|d| icon + d).to_vec(),
                    Stroke::new(1., colour),
                ));
            }
            if r.clicked() && !current {
                ui.ctx().open_url(OpenUrl::new_tab(url));
            }
        }
    }
    fn home_project_button(&mut self, ui: &mut Ui, width: f32, data: (&'static str, &str, &str, &str), look: Look) {
        let (id, title, description, asset) = data;
        let title = self.tr(title);
        let enabled = self.enabled(id);
        let (rect, r) =
            ui.allocate_exact_size(vec2(width, 102.), if enabled { Sense::click() } else { Sense::hover() });
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &title));
        let hover = enabled && (r.hovered() || r.has_focus());
        ui.painter().rect(
            rect,
            13.,
            if hover { look.home_focus() } else { look.home_surface() },
            Stroke::new(1., if hover { look.home_accent() } else { look.line }),
            StrokeKind::Inside,
        );
        let mut label = rect.left_center() + vec2(23., 0.);
        if width >= 200. {
            if let Some(image) = self.home_image(ui.ctx(), asset) {
                let image_rect = Rect::from_center_size(label + vec2(28., 0.), Vec2::splat(56.));
                Image::new(&image).paint_at(ui, image_rect);
            }
            label.x += 72.;
        }
        let painter = ui.painter().with_clip_rect(rect.shrink(7.).intersect(ui.clip_rect()));
        painter.text(
            label - vec2(0., 10.),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(16.),
            if enabled { look.text } else { look.home_disabled() },
        );
        let description = if description == "3mf" { description.to_owned() } else { self.tr(description) };
        painter.text(
            label + vec2(0., 10.),
            Align2::LEFT_CENTER,
            description,
            FontId::proportional(16.),
            look.home_disabled(),
        );
        if r.clicked() {
            self.action(id, ui.ctx());
        }
    }
    fn home_recent(&mut self, ui: &mut Ui, path: &Path, fallback: Option<&TextureHandle>, look: Look) -> bool {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let date = path.metadata().and_then(|m| m.modified()).ok().map(chrono::DateTime::<chrono::Local>::from);
        let (card, _) = ui.allocate_exact_size(vec2(184., 229.), Sense::hover());
        let art = Rect::from_min_size(card.min, Vec2::splat(184.));
        let hovered = ui.ctx().pointer_hover_pos().is_some_and(|pos| card.intersect(ui.clip_rect()).contains(pos));
        let r = ui.interact(art, Id::new(("recent project", path)), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
        let hover = hovered || r.has_focus();
        ui.painter().rect_filled(art, 13., if hover { look.home_focus() } else { look.header });
        let tex = self.pages.covers.entry(path.into()).or_insert_with(|| cover(ui.ctx(), path));
        if let Some(tex) = tex.as_ref().or(fallback) {
            Image::new(tex).corner_radius(8).paint_at(ui, art);
        }
        ui.painter().rect_stroke(
            art,
            13.,
            Stroke::new(1., if hover { look.home_accent() } else { look.line }),
            StrokeKind::Inside,
        );
        let mut actions = ui.new_child(
            UiBuilder::new()
                .id_salt(path)
                .max_rect(Rect::from_min_max(pos2(card.left(), art.bottom() + 5.), card.max))
                .layout(Layout::left_to_right(Align::Min)),
        );
        let reveal = self.tr("Show in folder");
        let focused = [actions.make_persistent_id(&reveal), actions.make_persistent_id("×")]
            .iter()
            .any(|id| ui.memory(|m| m.has_focus(*id)));
        let mut remove = false;
        if hover || focused {
            actions.spacing_mut().item_spacing.x = 0.;
            let button = home_button(&mut actions, &reveal, date.is_some(), HomeButton::Confirm, 100.);
            // Keep action targets alive while focus moves from the image to the card buttons.
            if button.clicked()
                && let Some(parent) = path.parent()
                && let Err(e) = open_path(parent)
            {
                self.message = e;
            }
            actions.add_space((card.width() - button.rect.width() - 24.).max(0.));
            let remove_label = self.tr("Remove");
            let r = home_button(&mut actions, "×", true, HomeButton::Alert, 24.).on_hover_text(&remove_label);
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &remove_label));
            remove = r.clicked();
        } else {
            actions.vertical(|ui| {
                ui.set_max_width(card.width());
                ui.spacing_mut().item_spacing.y = 0.;
                ui.add(Label::new(RichText::new(name.as_ref()).size(16.).color(look.text)).truncate());
                let date = date
                    .map_or_else(|| self.tr("File is missing"), |date| date.format("%Y-%m-%d %H:%M:%S").to_string());
                ui.label(RichText::new(date).size(16.).color(look.home_disabled()));
            });
        }
        if r.clicked() {
            self.request(files::Next::Open(path.into()), ui.ctx());
        }
        let r = r.on_hover_text_at_pointer(path.display().to_string());
        r.context_menu(|ui| {
            if ui.button(self.tr("Remove")).clicked() {
                remove = true;
                ui.close();
            }
            if ui.add_enabled(date.is_some(), Button::new(self.tr("Open Containing Folder"))).clicked() {
                if let Some(parent) = path.parent()
                    && let Err(e) = open_path(parent)
                {
                    self.message = e;
                }
                ui.close();
            }
        });
        remove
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
