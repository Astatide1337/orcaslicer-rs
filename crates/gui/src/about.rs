//! AboutDialog.cpp: the About dialog and its licence window.
use super::*;
use crate::controls::{Modal, title};
use crate::look::Look;
use egui::{Galley, Hyperlink, text::LayoutJob, text::TextFormat};
use std::sync::Arc;

const NAME: &str = "Orca Slicer";
const LICENCE: &str = "https://www.gnu.org/licenses/agpl-3.0.html";
const SITE: &str = "https://www.orcaslicer.com";
const PARAGRAPHS: [&str; 3] = [
    "Open-source slicing stands on a tradition of collaboration and attribution. Slic3r, created by Alessandro Ranellucci and the RepRap community, laid the foundation. PrusaSlicer by Prusa Research built on that work, Bambu Studio forked from PrusaSlicer, and SuperSlicer extended it with community-driven enhancements. Each project carried the work of its predecessors forward, crediting those who came before.",
    "OrcaSlicer began in that same spirit, drawing from PrusaSlicer, BambuStudio, SuperSlicer, and CuraSlicer. But it has since grown far beyond its origins — introducing advanced calibration tools, precise wall and seam control and hundreds of other features.",
    "Today, OrcaSlicer is the most widely used and actively developed open-source slicer in the 3D printing community. Many of its innovations have been adopted by other slicers, making it a driving force for the entire industry.",
];
const LIBRARIES: [(&str, &str); 36] = [
    ("Admesh", "https://admesh.readthedocs.io/"),
    ("Anti-Grain Geometry", "http://antigrain.com"),
    ("ArcWelderLib", "https://plugins.octoprint.org/plugins/arc_welder"),
    ("Boost", "http://www.boost.org"),
    ("Cereal", "http://uscilab.github.io/cereal"),
    ("CGAL", "https://www.cgal.org"),
    ("Clipper", "http://www.angusj.co"),
    ("libcurl", "https://curl.se/libcurl"),
    ("Draco", "https://google.github.io/draco/"),
    ("Eigen3", "http://eigen.tuxfamily.org"),
    ("Expat", "http://www.libexpat.org"),
    ("fast_float", "https://github.com/fastfloat/fast_float"),
    ("GLAD (Multi-Language GL Loader-Generator)", "https://github.com/Dav1dde/glad"),
    ("GLFW", "https://www.glfw.org"),
    ("GNU gettext", "https://www.gnu.org/software/gettext"),
    ("ImGUI", "https://github.com/ocornut/imgui"),
    ("ImGuizmo", "https://github.com/CedricGuillemet/ImGuizmo"),
    ("Libigl", "https://libigl.github.io"),
    ("libnest2d", "https://github.com/tamasmeszaros/libnest2d"),
    ("lib_fts", "https://www.forrestthewoods.com"),
    ("Mesa 3D", "https://mesa3d.org"),
    ("Miniz", "https://github.com/richgel999/miniz"),
    ("Nanosvg", "https://github.com/memononen/nanosvg"),
    ("nlohmann/json", "https://json.nlohmann.me"),
    ("Qhull", "http://qhull.org"),
    ("Open Cascade", "https://www.opencascade.com"),
    ("OpenGL", "https://www.opengl.org"),
    ("PoEdit", "https://poedit.net"),
    ("PrusaSlicer", "https://www.prusa3d.com"),
    ("Real-Time DXT1/DXT5 C compression library", "https://github.com/Cyan4973/RygsDXTc"),
    ("SemVer", "https://semver.org"),
    ("Shinyprofiler", "https://code.google.com/p/shinyprofiler"),
    ("SuperSlicer", "https://github.com/supermerill/SuperSlicer"),
    ("TBB", "https://www.intel.cn/content/www/cn/zh/developer/tools/oneapi/onetbb.html"),
    ("wxWidgets", "https://www.wxwidgets.org"),
    ("zlib", "http://zlib.net"),
];

fn link(ui: &mut Ui, text: &str, url: &str, size: f32, colour: Color32) {
    ui.scope(|ui| {
        ui.visuals_mut().hyperlink_color = colour;
        ui.add(Hyperlink::from_label_and_url(RichText::new(text).size(size), url));
    });
}

impl App {
    pub(crate) fn about_dialog(&mut self, ctx: &Context) {
        if !self.desktop.about {
            return;
        }
        let dark = ctx.style().visuals.dark_mode;
        let logo = self.icon(if dark { "OrcaSlicer_about_dark" } else { "OrcaSlicer_about" });
        let heading = self.tr("About %s").replace("%s", NAME);
        let shown = Modal::new(Id::new("about")).margin(0).show(ctx, |ui| {
            title(ui, &heading);
            let look = Look::of(ui);
            let (area, _) = ui.allocate_exact_size(vec2(560., 447.), Sense::hover());
            let at = |x: f32, y: f32| area.min + vec2(x, y);
            if let Some(logo) = logo {
                logo.fit_to_exact_size(vec2(560., 125.)).paint_at(ui, Rect::from_min_size(area.min, vec2(560., 125.)));
            }
            let small = look::TEXT * 12. / 14.;
            let build = self.tr("Build %s").replace("%s", option_env!("ORCA_BUILD_COMMIT").unwrap_or("Unknown"));
            let grey = Color32::from_gray(148);
            for (y, size, text) in [(51., look::TEXT * 1.85, env!("CARGO_PKG_VERSION")), (81., small, &*build)] {
                ui.painter().text(at(540., y), Align2::RIGHT_CENTER, text, FontId::proportional(size), grey);
            }
            let ink = if dark { look.soft } else { Color32::from_gray(107) };
            let mut top = 160.;
            for paragraph in PARAGRAPHS {
                let text = wrapped(ui, self.cat.tr(paragraph), small, ink, 520.);
                let height = text.size().y;
                ui.painter().galley(at(20., top), text, ink);
                top += height + 6.;
            }
            let copyright = self.tr("Copyright(C) 2026 OrcaSlicer Pte Ltd All Rights Reserved");
            let font = FontId::proportional(look::TEXT);
            ui.painter().text(at(20., 393.), Align2::LEFT_CENTER, copyright, font, ink);
            let site = Rect::from_min_size(at(22., 403.), vec2(300., 20.));
            let mut below = ui.new_child(UiBuilder::new().max_rect(site));
            link(&mut below, SITE, SITE, look::TEXT * 13. / 14., look::TEAL);
            let corner = Rect::from_min_max(at(340., 394.), at(540., 418.));
            let layout = Layout::right_to_left(Align::Center);
            let mut right = ui.new_child(UiBuilder::new().max_rect(corner).layout(layout));
            let text = RichText::new(self.cat.tr("License Info")).size(small);
            if right.add(egui::Button::new(text).min_size(vec2(86., 24.)).corner_radius(12)).clicked() {
                self.desktop.licence = true;
            }
        });
        let close = shown.should_close();
        if self.desktop.licence {
            self.licence_dialog(ctx);
        } else if close {
            self.desktop.about = false;
        }
    }

    fn licence_dialog(&mut self, ctx: &Context) {
        let heading = format!("{NAME} - {}", self.tr("License Info"));
        let shown = Modal::new(Id::new("licence")).margin(0).show(ctx, |ui| {
            title(ui, &heading);
            let look = Look::of(ui);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(900.);
            ui.add_space(5.);
            ui.separator();
            ui.add_space(15.);
            let height = 520_f32.min(ui.ctx().content_rect().height() - 120.);
            ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink(false).show(ui, |ui| {
                Frame::new().inner_margin(egui::Margin::symmetric(17, 2)).show(ui, |ui| {
                    let big = look::TEXT * 1.2;
                    let line = |ui: &mut Ui, text: String, size: f32| {
                        ui.label(RichText::new(text).size(size).color(look.text));
                    };
                    line(ui, self.tr("License"), big);
                    ui.horizontal_wrapped(|ui| {
                        line(ui, self.tr("Orca Slicer is licensed under "), big);
                        let name = self.tr("GNU Affero General Public License, version 3");
                        ui.scope(|ui| {
                            ui.visuals_mut().hyperlink_color = look.text;
                            let text = RichText::new(format!("{name}.")).underline();
                            ui.add(Hyperlink::from_label_and_url(text, LICENCE));
                        });
                    });
                    line(ui, format!("{}.", self.tr("Orca Slicer is based on PrusaSlicer and BambuStudio")), big);
                    ui.add_space(38.);
                    line(ui, self.tr("Libraries"), big);
                    let owners = "This software uses open source components whose copyright and other proprietary rights belong to their respective owners";
                    line(ui, format!("{}:", self.tr(owners)), big);
                    ui.add_space(19.);
                    for (name, url) in LIBRARIES {
                        line(ui, (*name).to_owned(), look::TEXT);
                        ui.scope(|ui| {
                            ui.visuals_mut().hyperlink_color = look.text;
                            ui.add(Hyperlink::from_label_and_url(RichText::new(url).underline(), url));
                        });
                        ui.add_space(19.);
                    }
                });
            });
        });
        if shown.should_close() {
            self.desktop.licence = false;
        }
    }
}

fn wrapped(ui: &Ui, text: &str, size: f32, colour: Color32, width: f32) -> Arc<Galley> {
    let format =
        TextFormat { font_id: FontId::proportional(size), color: colour, line_height: Some(15.), ..Default::default() };
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap.max_width = width;
    ui.painter().layout_job(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_closes_the_licence_window_first() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        app.desktop.about = true;
        app.desktop.licence = true;
        let ctx = Context::default();
        let frame = |app: &mut App, events| {
            let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| app.about_dialog(ctx));
        };
        let escape = || egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        frame(&mut app, vec![escape()]);
        assert!(app.desktop.about && !app.desktop.licence);
        frame(&mut app, vec![]);
        frame(&mut app, vec![escape()]);
        assert!(!app.desktop.about);
    }
}
