//! The Text window and the SVG import of the sketch menu.
use super::*;
use eframe::egui::{Context, Grid, Id};
use orca_cad::{SketchEntity, SketchPlane, import};

type Regions = Vec<Vec<Vec<[f64; 2]>>>;

pub(super) struct Text {
    content: String,
    height: String,
    plane: SketchPlane,
}

const FONT: &str = "HarmonyOS_Sans_SC_Regular.ttf";

/// The outlines as lines, so that they can be constrained and extruded like the rest of a sketch.
fn lines(regions: &Regions) -> impl Iterator<Item = SketchEntity> + '_ {
    regions.iter().flatten().flat_map(|ring| {
        ring.iter().enumerate().filter_map(move |(i, &p0)| {
            let p1 = ring[(i + 1) % ring.len()];
            (p0 != p1).then(|| SketchEntity { p0, p1, ..Default::default() })
        })
    })
}

impl Design {
    /// Text is a feature of its own: a sketch with work on it is kept, an empty one was only the plane.
    fn text_plane(&mut self) -> Option<(SketchPlane, Option<Feature>)> {
        let draft = self.draft.clone()?;
        let plane = draft.plane.clone();
        let keep = (!draft.entities.is_empty()).then_some(draft);
        self.close_sketch();
        Some((plane, keep))
    }

    /// `DesignPanel::add_imported_sketch`: art goes into the open sketch.
    fn add_to_sketch(&mut self, regions: &Regions) -> bool {
        if self.draft.is_none() {
            return false;
        }
        if let Some(f) = &mut self.draft {
            f.entities.extend(lines(regions));
        }
        true
    }
}

impl App {
    pub(super) fn open_design_text(&mut self, d: &Document) -> Result<(), String> {
        let (plane, keep) = self.design.text_plane().unwrap_or_else(|| (planes::plane(0), None));
        if let Some(sketch) = keep {
            self.append_sketch(d, sketch)?;
        }
        self.design.text = Some(Text { content: String::new(), height: "10".into(), plane });
        Ok(())
    }

    fn append_sketch(&mut self, d: &Document, mut f: Feature) -> Result<(), String> {
        let mut next = self.editor.design_doc().unwrap_or_else(|_| d.clone());
        next.origin = self.design_origin(&next);
        if f.name.is_empty() {
            f.name = format!("Sketch {}", next.recipe.features.len() + 1);
        }
        self.design.row = Some(next.recipe.features.len());
        next.recipe.features.push(f);
        self.editor.keep_design(&next)?;
        self.design.view.stamp += 1;
        Ok(())
    }

    pub(super) fn import_svg(&mut self, d: &Document) -> Result<(), String> {
        let Some(path) = crate::dialog::pick("*.svg")? else { return Ok(()) };
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        let regions = import::svg(&data, 1.)?;
        if regions.is_empty() {
            return Err("No importable geometry found".into());
        }
        let name = self.tr("SVG");
        if self.design.add_to_sketch(&regions) {
            let text = self.tr("%s added to the sketch — Confirm to commit it").replace("%s", &name);
            self.design.say(text);
            return Ok(());
        }
        let number = d.recipe.features.len() + 1;
        let plane = planes::plane(0);
        let f = Feature { name: format!("{name} {number}"), plane, imported_regions: regions, ..Default::default() };
        self.append_sketch(d, f)
    }

    pub(super) fn text_dialog(&mut self, ctx: &Context, d: &Document) -> Result<(), String> {
        let Some(mut text) = self.design.text.take() else { return Ok(()) };
        let title = self.tr("Text");
        let height = tools::parse(&text.height).filter(|h| *h > 0.);
        let (mut ok, mut cancel) = (false, false);
        let shown = crate::controls::Modal::new(Id::new("design_text")).show(ctx, |ui| {
            crate::controls::title(ui, &title);
            Grid::new("design_text_grid").num_columns(2).spacing([10., 8.]).show(ui, |ui| {
                ui.label(self.tr("Text"));
                crate::controls::field(ui, &mut text.content, 260.);
                ui.end_row();
                ui.label(self.tr("Height"));
                ui.horizontal(|ui| {
                    crate::controls::field(ui, &mut text.height, 80.);
                    ui.label(self.tr("mm"));
                });
                ui.end_row();
            });
            crate::controls::answers(ui, |ui| {
                let ready = !text.content.trim().is_empty() && height.is_some();
                ok = crate::controls::main(ui, ready, self.tr("OK")).clicked();
                cancel = crate::controls::other(ui, true, self.tr("Cancel")).clicked();
            });
        });
        if let (true, Some(height)) = (ok, height) {
            let bytes = std::fs::read(self.root.join("fonts").join(FONT)).map_err(|e| e.to_string())?;
            let imported_regions = import::text(&bytes, &text.content, height as f32)?;
            let f = Feature {
                name: format!("{title} {}", d.recipe.features.len() + 1),
                text_string: text.content,
                text_height: height,
                text_font: FONT.into(),
                plane: text.plane,
                imported_regions,
                ..Default::default()
            };
            self.append_sketch(d, f)?;
        } else if !cancel && !shown.should_close() {
            self.design.text = Some(text);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_goes_into_the_open_sketch() {
        let square: Regions = vec![vec![vec![[0., 0.], [10., 0.], [10., 10.], [0., 10.]]]];
        let mut design = Design::default();
        assert!(!design.add_to_sketch(&square));
        design.draft = Some(Feature::default());
        assert!(design.add_to_sketch(&square));
        assert_eq!(design.draft.as_ref().unwrap().entities.len(), 4);
        // Its lines are not one shape, so undo takes them one by one.
        design.step_sketch(false);
        assert_eq!(design.draft.unwrap().entities.len(), 3);
    }

    #[test]
    fn text_keeps_a_sketch_with_work_and_drops_an_empty_one() {
        let mut design = Design { draft: Some(Feature::default()), ..Default::default() };
        assert!(design.text_plane().unwrap().1.is_none() && design.draft.is_none());
        let entities = vec![SketchEntity { p1: [1., 0.], ..Default::default() }];
        design.draft = Some(Feature { entities, ..Default::default() });
        assert!(design.text_plane().unwrap().1.is_some());
    }
}
