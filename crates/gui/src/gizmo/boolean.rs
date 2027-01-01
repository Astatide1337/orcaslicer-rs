//! GLGizmoMeshBoolean.cpp. Pick source and tool within one object.
use super::*;
use crate::panel::im::{ICON, Im, MARGIN, PLAIN};
use orca_edit::BooleanOp;
use orca_model::{ModelObject, TriangleSelector};

#[derive(Default)]
pub(super) struct Boolean {
    pub(super) operation: usize,
    operands: [Option<usize>; 2],
    active: usize,
    pub(super) delete: [bool; 3],
}

const LABELS: [&str; 3] = ["Union", "Difference", "Intersection"];
impl Boolean {
    pub fn pick(&mut self, i: usize) {
        if self.operands[1 - self.active] == Some(i) {
            self.operands[1 - self.active] = None;
        }
        self.operands[self.active] = Some(i);
        self.active = 1;
    }
    pub fn reset_operands(&mut self) {
        self.operands = [None; 2];
        self.active = 0;
    }
    /// The corners of the boxes around the operands: white for the source, teal for the tool.
    fn boxes(&self, o: &ModelObject, copy: usize) -> Vec<(Vec3, Vec<[Vec3; 2]>)> {
        let colors = [Vec3::ONE, Vec3::new(0., 150., 136.) / 255.];
        let chosen = self.operands.iter().zip(colors);
        chosen
            .filter_map(|(part, color)| {
                let volume = o.volumes.get((*part)?)?;
                let transform = o.instances[copy].transform.compose(volume.transform);
                let mut bounds = orca_geometry::BoundingBoxf3::default();
                let hull = volume.convex_hull().unwrap_or_else(|_| volume.mesh.clone());
                for p in hull.vertices() {
                    bounds.merge(transform.transform_point(p.map(f64::from)));
                }
                let [low, high] = [bounds.min, bounds.max].map(|p| p.map(|v| v as f32).into());
                Some((color, crate::viewport::box_corners(low, high)))
            })
            .collect()
    }
    pub fn controls(
        &mut self,
        im: &mut Im<'_>,
        o: &ModelObject,
        tr: impl Fn(&str) -> String,
        close: Option<Image<'static>>,
    ) -> bool {
        im.pad = PLAIN;
        let tabs = LABELS.map(&tr);
        let wide = (im.widest(tabs.iter().map(String::as_str)) + 2. * im.pad.x).floor();
        for (i, label) in tabs.iter().enumerate() {
            if i > 0 {
                im.same_line_after(0.);
            }
            if im.tab(("operation", i), label, wide, self.operation == i, 0).clicked() {
                self.operation = i;
            }
        }
        let names = if self.operation == 1 { ["Subtract from", "Subtract with"] } else { ["Part 1", "Part 2"] };
        let caps = ["Source Volume", "Tool Volume", "Subtract from", "Subtract with"].map(&tr);
        let column = (MARGIN.x + im.space.x + im.widest(caps.iter().map(String::as_str))).floor();
        let select = ["Select", "1 selected"].map(&tr);
        let wide = (im.widest(select.iter().map(String::as_str)) + 2. * im.pad.x).floor();
        for (i, name) in names.into_iter().enumerate() {
            let part = self.operands[i].and_then(|v| o.volumes.get(v));
            im.align();
            im.text(&tr(name));
            im.same_line(column);
            if im.tab(("operand", i), &select[usize::from(part.is_some())], wide, self.active == i, 2).clicked() {
                self.active = i;
            }
            if let Some(part) = part {
                im.same_line(0.);
                im.align();
                im.text(&part.name);
                im.same_line(0.);
                // The glyph is larger than what the padding leaves of its button.
                let r = im.icon_button(("clear", i), None, "", Vec2::splat(18.));
                if let Some(close) = &close {
                    let ink = crate::panel::ink(look::Look::of(im.ui));
                    close
                        .clone()
                        .tint(ink)
                        .paint_at(im.ui, Rect::from_min_size(r.rect.min + im.pad, Vec2::splat(ICON)));
                }
                if r.clicked() {
                    self.operands[i] = None;
                }
            }
        }
        if self.operation != 0 {
            im.check(&tr("Delete input"), &mut self.delete[self.operation]);
        }
        im.operate(&tabs[self.operation], self.operands.iter().all(Option::is_some)).clicked()
    }
    pub fn apply(&self, o: &mut ModelObject, keep_paint: bool) -> Result<(), String> {
        let [Some(a), Some(b)] = self.operands else { return Err("Choose two parts".into()) };
        let op = [BooleanOp::Union, BooleanOp::Difference, BooleanOp::Intersection][self.operation];
        let mesh = orca_edit::boolean_volumes(&o.volumes[a], &o.volumes[b], op, crate::edit_worker::progress)?;
        if mesh.indices().is_empty() {
            return Err("Boolean result is empty".into());
        }
        let sinking = o.min_max_z().is_some_and(|z| z[0] < -0.001);
        let mut output = ModelObject::default();
        let v = output.add_volume(mesh, o.volumes[a].kind);
        v.name = format!("{} - {}", o.volumes[a].name, LABELS[self.operation].to_lowercase());
        v.config = o.volumes[a].config.clone();
        v.material_id = o.volumes[a].material_id.clone();
        for index in [a, b] {
            if !keep_paint || index == b && self.operation == 1 {
                break;
            }
            let src = &o.volumes[index];
            let mut source = (*src.mesh).clone();
            source.transform(src.transform, false);
            for (old, new) in [
                (&src.seam_facets, &mut v.seam_facets),
                (&src.supported_facets, &mut v.supported_facets),
                (&src.fuzzy_skin_facets, &mut v.fuzzy_skin_facets),
                (&src.mmu_segmentation_facets, &mut v.mmu_segmentation_facets),
            ] {
                if !old.is_empty() {
                    *new = TriangleSelector::remap_painting(&source, old, &v.mesh, v.transform, Some(new))
                }
            }
        }
        o.volumes[a] = output.volumes.pop().unwrap();
        if self.operation == 0 || self.delete[self.operation] {
            o.volumes.remove(b);
            if let [only] = o.volumes.as_mut_slice() {
                for instance in &mut o.instances {
                    instance.transform = instance.transform.compose(only.transform);
                }
                only.transform = Transformation::default();
            }
        }
        if !sinking || o.min_max_z().is_some_and(|z| z[0] >= -0.001) {
            o.ensure_on_bed(false)
        }
        Ok(())
    }
}

impl Gizmo {
    pub(crate) fn operand_boxes(
        &self,
        scene: &scene::Scene,
        (object, copy): (usize, usize),
    ) -> Vec<(Vec3, Vec<[Vec3; 2]>)> {
        self.boolean.boxes(&scene.model.objects[object], copy)
    }
}

#[test]
fn replacing_an_operand_clears_the_duplicate_and_keeps_selecting_tool() {
    let mut boolean = Boolean::default();
    boolean.pick(0);
    boolean.pick(1);
    boolean.pick(0);
    assert_eq!(boolean.operands, [None, Some(0)]);
    assert_eq!(boolean.active, 1);
    boolean.active = 0;
    boolean.pick(0);
    assert_eq!(boolean.operands, [Some(0), None]);
    assert_eq!(boolean.active, 1);
}
