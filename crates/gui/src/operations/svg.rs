//! GLGizmoSVG placement. Keep the original SVG for editing after 3MF reload.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
}
impl Side {
    fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Bottom => "Bottom",
            Self::Front => "Front",
            Self::Back => "Back",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }
    const ALL: [Self; 6] = [Self::Top, Self::Bottom, Self::Front, Self::Back, Self::Left, Self::Right];
    fn frame(self) -> orca_geometry::Transformation {
        orca_geometry::Transformation::from_linear(match self {
            Self::Top => [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            Self::Bottom => [[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]],
            Self::Front => [[1., 0., 0.], [0., 0., -1.], [0., 1., 0.]],
            Self::Back => [[-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]],
            Self::Left => [[0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]],
            Self::Right => [[0., 0., 1.], [1., 0., 0.], [0., 1., 0.]],
        })
    }
    fn from_frame(t: orca_geometry::Transformation) -> Self {
        let m = t.linear();
        Self::ALL
            .into_iter()
            .max_by(|a, b| {
                let score = |s: Self| s.frame().linear().iter().zip(m).map(|(row, r)| row[2] * r[2]).sum::<f64>();
                score(*a).total_cmp(&score(*b))
            })
            .unwrap()
    }
}

use super::*;
use orca_geometry::{Transformation, assemble_transform};
use orca_model::{EmbossShape, ModelObject, ModelVolumeType, SvgFile};

pub(crate) struct Svg {
    pub file: PathBuf,
    pub depth: f64,
    pub negative: bool,
    pub scale: f64,
    pub(in crate::operations) side: Side,
    pub surface: bool,
    pub mirror: [bool; 2],
    pub angle: f64,
    pub distance: f64,
    pub target: Option<usize>,
    pub data: Option<Arc<[u8]>>,
}
impl Default for Svg {
    fn default() -> Self {
        Self {
            file: PathBuf::new(),
            depth: 1.,
            negative: false,
            scale: 100.,
            side: Side::Top,
            surface: false,
            mirror: [false; 2],
            angle: 0.,
            distance: 0.,
            target: None,
            data: None,
        }
    }
}
const UNIT: f64 = 25.4 / 9_600_000.;
impl Svg {
    fn frame(&self) -> Transformation {
        let [x, y] = self.mirror.map(|m| if m { -1. } else { 1. });
        self.side.frame().compose(assemble_transform([0.; 3], [0., 0., self.angle.to_radians()], [1.; 3], [x, y, 1.]))
    }
    fn select(&mut self, o: &ModelObject, target: Option<usize>) {
        *self = Self::default();
        let Some(i) = target else { return };
        let v = &o.volumes[i];
        let Some(shape) = &v.emboss_shape else { return };
        let Some(file) = &shape.svg_file else { return };
        self.target = target;
        self.file = PathBuf::from(&file.path);
        self.data = file.file_data.clone();
        self.depth = shape.depth;
        self.negative = !v.is_model_part();
        self.surface = shape.use_surface;
        self.scale = shape.scale / UNIT;
        let world = o.instances[0].transform.compose(v.transform);
        self.side = Side::from_frame(world);
        let rot = self.side.frame().inverse().compose(world).linear();
        if !self.surface {
            let local = self.side.frame().inverse().compose(o.instances[0].transform);
            let z = |part: &orca_model::ModelVolume| {
                let t = local.compose(part.transform);
                part.mesh.vertices().iter().map(|&p| t.transform_point_f32(p)[2]).fold(f32::NEG_INFINITY, f32::max)
            };
            let base = o
                .volumes
                .iter()
                .enumerate()
                .filter(|(j, p)| *j != i && p.is_model_part())
                .map(|(_, p)| z(p))
                .fold(f32::NEG_INFINITY, f32::max);
            if base.is_finite() {
                self.distance = f64::from(z(v) - base) - if self.negative { 0.01 } else { self.depth };
            }
        }
        self.angle = rot[1][0].atan2(rot[0][0]).to_degrees();
        self.mirror[1] = rot[0][0] * rot[1][1] - rot[0][1] * rot[1][0] < 0.;
    }
    pub(super) fn controls(
        &mut self,
        ui: &mut Ui,
        object: Option<&ModelObject>,
        message: &mut String,
        cat: &Language,
    ) -> bool {
        crate::controls::title(ui, cat.tr("SVG"));
        if let Some(o) = object {
            let mut target = self.target;
            ComboBox::from_id_salt("svg target")
                .selected_text(target.map_or(cat.tr("New SVG"), |i| o.volumes[i].name.as_str()))
                .show_ui(ui, |ui| {
                    crate::controls::row_value(ui, &mut target, None, cat.tr("New SVG"));
                    for (i, v) in o.volumes.iter().enumerate() {
                        if v.emboss_shape
                            .as_ref()
                            .and_then(|e| e.svg_file.as_ref())
                            .is_some_and(|f| f.file_data.is_some())
                        {
                            crate::controls::row_value(ui, &mut target, Some(i), &v.name);
                        }
                    }
                });
            if target != self.target {
                self.select(o, target)
            }
        }
        if ui.button(self.file.file_name().and_then(|p| p.to_str()).unwrap_or(cat.tr("Load SVG"))).clicked() {
            match dialog::pick("*.svg *.SVG") {
                Ok(Some(path)) => {
                    self.file = path;
                    self.data = None;
                }
                Err(e) => *message = e,
                _ => (),
            }
        }
        ui.add(DragValue::new(&mut self.scale).range(0.01..=10000.).prefix(format!("{} ", cat.tr("Size"))).suffix("%"));
        ui.add(
            DragValue::new(&mut self.depth)
                .speed(0.1)
                .range(0.01..=100.)
                .prefix(format!("{} ", cat.tr("Depth")))
                .suffix(" mm"),
        );
        let has_base = object.is_some_and(|o| has_emboss_base(o, self.target));
        ui.add_enabled(has_base || self.surface, Checkbox::new(&mut self.surface, cat.tr("Use surface")));
        if object.is_some() {
            ComboBox::from_id_salt("svg side").selected_text(self.side.label()).show_ui(ui, |ui| {
                for side in Side::ALL {
                    crate::controls::row_value(ui, &mut self.side, side, side.label());
                }
            });
        }
        ui.add_enabled(
            has_base && !self.surface,
            DragValue::new(&mut self.distance).speed(0.1).prefix(format!("{} ", cat.tr("From surface"))).suffix(" mm"),
        );
        ui.add(DragValue::new(&mut self.angle).prefix(format!("{} ", cat.tr("Rotation"))).suffix("°"));
        crate::controls::tick(ui, &mut self.mirror[0], cat.tr("Mirror vertically"));
        crate::controls::tick(ui, &mut self.mirror[1], cat.tr("Mirror horizontally"));
        ui.add_enabled(has_base, Checkbox::new(&mut self.negative, cat.tr("Engrave")));
        ui.add_enabled(self.data.is_some() || self.file.is_file(), Button::new(cat.tr("Apply"))).clicked()
    }
    pub(super) fn apply(&self, o: &mut ModelObject) -> Result<(), String> {
        use orca_edit::emboss;
        let data = match &self.data {
            Some(data) => data.clone(),
            None => std::fs::read(&self.file).map_err(|e| e.to_string())?.into(),
        };
        let paths =
            orca_geometry::union_ex(&emboss::svg_polygons(&data, 1000., 0.1, |_| crate::edit_worker::progress(0, 0))?);
        if paths.is_empty() {
            return Err("No filled outlines".into());
        }
        let scale = self.scale * UNIT;
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for p in paths.iter().flat_map(|p| &p.contour.points) {
            for (i, v) in [p.x, p.y].into_iter().enumerate() {
                lo[i] = lo[i].min(v as f64);
                hi[i] = hi[i].max(v as f64);
            }
        }
        let standalone = !has_emboss_base(o, self.target);
        if standalone && (self.surface || self.negative) {
            return Err("No base mesh".into());
        }
        let original = (standalone && self.target.is_some()).then(|| o.instance_bounding_box(&o.instances[0], false));
        let old = self.target.map(|i| o.volumes.remove(i));
        let local = self.frame().inverse().compose(o.instances[0].transform);
        let mut base = o.raw_mesh();
        base.transform(local, true);
        let anchor = if standalone {
            original.map_or([0.; 3], |bounds| {
                let [x, y, _] = bounds.center();
                [x as f32, y as f32, bounds.min[2] as f32]
            })
        } else {
            let (min, max) = base.bounds();
            let mut anchor = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5, max[2]];
            if let Some(previous) = &old {
                let relative = local.compose(previous.transform);
                if Side::from_frame(relative) == Side::Top {
                    anchor[..2].copy_from_slice(&relative.offset().map(|v| v as f32)[..2]);
                }
            }
            anchor
        };
        let center = std::array::from_fn(|i| f64::from(anchor[i]) - (lo[i] + hi[i]) * scale * 0.5);
        let mut mesh = if self.surface {
            emboss::surface::cut_surface(&paths, scale, center, &base, crate::edit_worker::progress)?
                .model(self.depth as f32, self.negative)?
        } else {
            let overlap = if standalone { 0. } else { 0.01 };
            let mut tr = Transformation::from_linear([[scale, 0., 0.], [0., scale, 0.], [0., 0., 1.]]);
            tr.set_offset([
                center[0],
                center[1],
                f64::from(anchor[2]) + self.distance - if self.negative { self.depth } else { overlap },
            ]);
            emboss::polygons_to_model(&paths, tr, [0., 0., self.depth + overlap], crate::edit_worker::progress)?
        };
        mesh.translate(anchor.map(|x| -x));
        let kind = if self.negative { ModelVolumeType::NegativeVolume } else { ModelVolumeType::ModelPart };
        let v = o.add_shared_volume(Arc::new(mesh), kind);
        v.transform.set_offset(anchor.map(f64::from));
        v.transform = local.inverse().compose(v.transform);
        v.name = self.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        v.emboss_shape = Some(EmbossShape {
            final_shape: paths,
            scale,
            depth: self.depth,
            use_surface: self.surface,
            svg_file: Some(SvgFile {
                path: self.file.to_string_lossy().into_owned(),
                path_in_3mf: format!("3D/emboss-{}.svg", v.id.0),
                file_data: Some(data),
            }),
            ..Default::default()
        });
        if let (Some(index), Some(previous)) = (self.target, old) {
            v.id = previous.id;
            v.config = previous.config;
            v.material_id = previous.material_id;
            let replacement = o.volumes.pop().unwrap();
            o.volumes.insert(index, replacement);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_embedded_side_svg() -> Result<(), String> {
        let mut editor = Editor::default();
        editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("corner.svg");
        let source =
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="16"><path d="M0 0L24 0L12 16Z"/></svg>"#;
        std::fs::write(&file, source).unwrap();
        let svg = Svg {
            file: file.clone(),
            surface: true,
            side: Side::Right,
            angle: 30.,
            mirror: [false, true],
            ..Default::default()
        };
        editor.edit(|s| svg.apply(&mut s.model.objects[0]))?;
        std::fs::remove_file(file).unwrap();
        let path = dir.path().join("side.3mf");
        job::save_new(&path, &editor.scene.project()?)?;
        let mut copy = Editor::default();
        copy.load(&path)?;
        let mut edit = Svg::default();
        let o = &copy.scene.model.objects[0];
        let id = o.volumes[1].id;
        edit.select(o, Some(1));
        assert_eq!(edit.data.as_deref(), Some(source.as_slice()));
        assert_eq!(edit.side, Side::Right);
        assert!(edit.surface && edit.mirror[1] && (edit.angle - 30.).abs() < 1e-4);
        edit.negative = true;
        edit.depth = 2.;
        copy.edit(|s| edit.apply(&mut s.model.objects[0]))?;
        let o = &copy.scene.model.objects[0];
        assert_eq!(o.volumes.len(), 2);
        assert_eq!(o.volumes[1].id, id);
        assert!(!o.volumes[1].is_model_part());
        copy.command("undo")?;
        assert!(copy.scene.model.objects[0].volumes[1].is_model_part());
        Ok(())
    }
}
