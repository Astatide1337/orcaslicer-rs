//! GLCanvas3D::LayersEditing. All profile arithmetic belongs to Slicing.cpp.
use super::*;
use orca_model::ObjectId;
use orca_slicer::{print::Print, slicing::*};
pub(super) struct Layers {
    id: ObjectId,
    params: SlicingParameters,
    quality: f32,
    smoothing: Smoothing,
    band: f32,
}
enum Edit {
    Reset,
    Adaptive,
    Smooth,
    Stroke(f64, LayerHeightEdit),
}
impl Layers {
    pub fn start(s: &scene::Scene) -> Result<Self, String> {
        let i = *s.selected.first().ok_or("Select an object")?;
        let id = s.model.objects[i].id;
        let mut print = Print::default();
        print.apply(s.model.clone(), s.config.clone()).map_err(|e| e.to_string())?;
        let obj = print.objects.into_iter().find(|o| o.model.id == id).ok_or("Select a printable object")?;
        Ok(Self { id, params: obj.slicing, quality: 0.5, smoothing: Smoothing::default(), band: 2. })
    }
    fn profile(&self, o: &orca_model::ModelObject) -> Vec<f64> {
        let own = o.layer_height_profile.get();
        let p = &self.params;
        if own.len() >= 2
            && own.len().is_multiple_of(2)
            && (own[own.len() - 2] - p.object_uncompensated_height()).abs() <= 1e-3
            && own[1] == p.first_object_layer_height
        {
            own.to_vec()
        } else {
            layer_height_profile_from_ranges(p, &o.layer_config_ranges)
        }
    }
    fn apply(&self, e: &mut Editor, edit: Edit) -> Result<(), String> {
        e.stroke(matches!(edit, Edit::Stroke(..)), |s| {
            let o = s.model.objects.iter_mut().find(|o| o.id == self.id).ok_or("Object changed")?;
            let mut profile = self.profile(o);
            match edit {
                Edit::Adaptive => profile = layer_height_profile_adaptive(&self.params, o, self.quality),
                Edit::Smooth => profile = smooth_height_profile(&profile, &self.params, self.smoothing),
                Edit::Reset => profile.clear(),
                Edit::Stroke(z, action) => adjust_layer_height_profile(
                    o,
                    &self.params,
                    &mut profile,
                    z,
                    f64::from(0.005f32),
                    self.band.into(),
                    action,
                ),
            }
            o.layer_height_profile.set(profile);
            Ok(())
        })
    }
}
impl App {
    pub(super) fn layer_panel(&mut self, ctx: &Context) {
        let Some(mut l) = self.prepare.layers.take() else { return };
        let s = &self.editor.scene;
        let Some(o) =
            s.selected.first().and_then(|&i| s.model.objects.get(i)).filter(|o| o.id == l.id && s.selected.len() == 1)
        else {
            return;
        };
        let mut edit = None;
        let mut open = true;
        Window::new(self.tr("Variable layer height")).open(&mut open).default_pos(pos2(375., 135.)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    if ui.button(self.tr("Adaptive")).clicked() {
                        edit = Some(Edit::Adaptive);
                    }
                    ui.add(Slider::new(&mut l.quality, 0.0..=1.).text(self.tr("Quality / Speed")));
                    ui.add(Slider::new(&mut l.smoothing.radius, 1..=10).text(self.tr("Radius")));
                    crate::controls::tick(ui, &mut l.smoothing.keep_min, self.tr("Keep min"));
                    if ui.button(self.tr("Smooth")).clicked() {
                        edit = Some(Edit::Smooth)
                    }
                    if ui.button(self.tr("Reset")).clicked() {
                        edit = Some(Edit::Reset)
                    }
                    for (key, name) in [
                        ("Left mouse button", "Add detail"),
                        ("Right mouse button", "Remove detail"),
                        ("Shift + Left mouse button", "Reset to base"),
                        ("Shift + Right mouse button", "Smooth"),
                    ] {
                        ui.label(format!("{}   {}", self.tr(key), self.tr(name)));
                    }
                });
                let (rect, r) = ui.allocate_exact_size(vec2(96., 325.), Sense::click_and_drag());
                ui.painter().rect_filled(rect, 0., ui.visuals().extreme_bg_color);
                let h = l.params.object_uncompensated_height();
                let profile = l.profile(o);
                let points = profile
                    .chunks_exact(2)
                    .map(|v| {
                        pos2(
                            rect.left() + rect.width() * (v[1] / l.params.max_layer_height) as f32,
                            rect.bottom() - rect.height() * (v[0] / h) as f32,
                        )
                    })
                    .collect();
                ui.painter_at(rect).add(Shape::line(points, Stroke::new(2., Color32::from_rgb(0, 165, 145))));
                if r.hovered() {
                    l.band = (l.band * (1. + 0.1 * ui.input(|i| i.raw_scroll_delta.y) / 40.)).clamp(1.5, 10.);
                }
                if let Some(p) = r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on()) {
                    let z = h * f64::from(((rect.bottom() - p.y - 1.) / rect.height()).clamp(0., 1.));
                    let action = ui.input(|i| match (i.modifiers.shift, i.pointer.secondary_down()) {
                        (true, true) => LayerHeightEdit::Smooth,
                        (true, false) => LayerHeightEdit::Reduce,
                        (false, true) => LayerHeightEdit::Increase,
                        _ => LayerHeightEdit::Decrease,
                    });
                    edit = Some(Edit::Stroke(z, action));
                }
            });
        });
        if let Some(action) = edit
            && let Err(error) = l.apply(&mut self.editor, action)
        {
            self.message = error;
        }
        if open && !ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.prepare.layers = Some(l);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_and_undo() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let l = Layers::start(&e.scene)?;
        let mut expected = l.profile(&e.scene.model.objects[0]);
        for z in [5., 6., 7.] {
            adjust_layer_height_profile(
                &e.scene.model.objects[0],
                &l.params,
                &mut expected,
                z,
                0.005f32.into(),
                2.,
                LayerHeightEdit::Decrease,
            );
            l.apply(&mut e, Edit::Stroke(z, LayerHeightEdit::Decrease))?;
        }
        assert_eq!(e.scene.model.objects[0].layer_height_profile.get(), expected);
        e.command("undo")?;
        assert!(e.scene.model.objects[0].layer_height_profile.is_empty());
        l.apply(&mut e, Edit::Adaptive)?;
        l.apply(&mut e, Edit::Smooth)?;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layers.3mf");
        job::save_new(&path, &e.scene.project()?)?;
        let mut read = Editor::default();
        read.load(&path)?;
        let actual = read.scene.model.objects[0].layer_height_profile.get();
        let original = e.scene.model.objects[0].layer_height_profile.get();
        assert!(!original.is_empty());
        assert_eq!(original.len(), actual.len());
        for (a, b) in actual.iter().zip(original) {
            assert!((a - b).abs() < 1e-5);
        }
        Ok(())
    }
}
