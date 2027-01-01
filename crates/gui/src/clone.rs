//! CloneDialog.cpp and the placement of pasted copies from Selection.cpp and GLCanvas3D.cpp.
use super::*;
use orca_geometry::{BoundingBoxf3, Point, Polygon, Vec3d};
use orca_model::ModelObject;
use scene::Scene;

const HULL: &str = "Could not determine the outline of an object";

impl Scene {
    fn outlines(&self, objects: &[ModelObject]) -> Result<Vec<Polygon>, String> {
        let scale = self.plates.shapes.scale;
        let hull = |o: &ModelObject, t| o.convex_hull_2d(t, scale).map_err(|_| HULL.to_owned());
        objects.iter().flat_map(|o| o.instances.iter().map(move |i| hull(o, i.transform))).collect()
    }
    /// The nearest cell of a grid through `start`. A cell counts as free as soon as one object leaves its center
    /// uncovered, so with several objects on the bed a copy may land on its source, as it does in the original.
    fn nearest_empty_cell(&self, outlines: &[Polygon], start: [f32; 2], step: [f32; 2]) -> [f32; 2] {
        let bed = self.plates.plates[self.current].get_build_volume(false);
        let scale = self.plates.shapes.scale;
        let first = |k: usize| {
            let (start, step) = (f64::from(start[k]), f64::from(step[k]));
            (start - step * ((start - bed.min[k]) / step).trunc()) as f32
        };
        let cells = |k: usize| {
            let end = bed.max[k] - f64::from(step[k] / 2.);
            std::iter::successors(Some(first(k)), move |v| Some(v + step[k])).take_while(move |v| f64::from(*v) < end)
        };
        let middle = |k: usize| ((bed.min[k] + bed.max[k]) / 2.) as f32;
        let from = if start[0] < 0. && start[1] < 0. { [middle(0), middle(1)] } else { start };
        let cells: Vec<_> = cells(0).flat_map(|x| cells(1).map(move |y| [x, y])).collect();
        let mut free = vec![];
        for outline in outlines.iter().filter(|p| !p.points.is_empty()) {
            free.extend(
                cells
                    .iter()
                    .copied()
                    .filter(|&[x, y]| !outline.contains(Point::new_scale(scale, f64::from(x), f64::from(y)), true)),
            );
        }
        // Which of the equally near cells comes first is up to the sort.
        let distance = |c: &[f32; 2]| ((c[0] - from[0]).powi(2) + (c[1] - from[1]).powi(2)).sqrt();
        orca_geometry::cxx_sort::sort_by(&mut free, |a, b| distance(a) < distance(b));
        let offset = self.instance_offset() as f32;
        free.first().copied().unwrap_or([start[0] + offset, start[1] + offset])
    }
    pub(super) fn design_cell(&self) -> Result<[f32; 2], String> {
        let [x, y, _] = self.center();
        let outlines = self.outlines(&self.model.objects)?;
        Ok(self.nearest_empty_cell(&outlines, [x as f32, y as f32], [10.; 2]))
    }
    /// Adds copies of whole objects next to their sources and selects them. Several objects keep their arrangement.
    pub(crate) fn paste_objects(&mut self, sources: &[ModelObject], times: usize) -> Result<(), String> {
        let mut outlines = self.outlines(&self.model.objects)?;
        for _ in 0..times {
            self.selected.clear();
            self.focus = None;
            let (mut boxes, mut all) = (vec![], BoundingBoxf3::default());
            for source in sources {
                let front = source.instances.first().ok_or("Select an object")?;
                let b = source.instance_convex_hull_bounding_box(front, false).map_err(|_| HULL)?;
                all.merge(b.min);
                all.merge(b.max);
                boxes.push((front.transform.offset(), b));
            }
            let mut shift = [0.; 2];
            if sources.len() > 1 {
                let size: [f64; 2] = std::array::from_fn(|k| all.max[k] - all.min[k]);
                shift = if size[0] < size[1] { [size[0], 0.] } else { [0., size[1]] };
            }
            let plate = &self.plates.plates[self.current];
            let volume = plate.get_build_volume(false);
            let middle: Vec3d = std::array::from_fn(|k| (volume.min[k] + volume.max[k]) / 2.);
            let mut cell = [0f32; 2];
            for (i, (source, (offset, b))) in sources.iter().zip(&boxes).enumerate() {
                let inside = volume.intersects(*b);
                let start: [f64; 2] =
                    if inside { std::array::from_fn(|k| (b.min[k] + b.max[k]) / 2.) } else { [middle[0], middle[1]] };
                let height = if inside { offset[2] } else { middle[2] };
                if i == 0 || sources.len() == 1 {
                    let step = [0, 1].map(|k| (b.max[k] - b.min[k] + 1.) as f32);
                    // The original looks for the place when the copy is in the scene already, on its source.
                    let before = outlines.len();
                    outlines.extend(self.outlines(std::slice::from_ref(source))?);
                    cell = self.nearest_empty_cell(&outlines, start.map(|v| v as f32), step);
                    outlines.truncate(before);
                }
                let target: [f64; 2] = std::array::from_fn(|k| {
                    f64::from(cell[k])
                        + if sources.len() > 1 {
                            shift[k] + offset[k] - boxes[0].0[k]
                        } else if inside {
                            offset[k] - start[k]
                        } else {
                            0.
                        }
                });
                let mut copy = source.duplicate();
                for instance in &mut copy.instances {
                    instance.transform.set_offset([target[0], target[1], height]);
                    instance.assemble = None;
                }
                if copy.auto_drop {
                    copy.ensure_on_bed(false);
                }
                outlines.extend(self.outlines(std::slice::from_ref(&copy))?);
                self.selected.insert(self.model.objects.len());
                self.model.objects.push(copy);
            }
        }
        Ok(())
    }
    /// Adds copies of parts to the selected object: in place for its own parts, beside it for foreign ones.
    pub(crate) fn paste_part(&mut self, source: &ModelObject, times: usize) -> Result<(), String> {
        let target = *self.selected.first().ok_or("Select an object")?;
        let object = &mut self.model.objects[target];
        let (Some(from), Some(to)) = (source.instances.first(), object.instances.first()) else {
            return Err("Select an object".into());
        };
        let to = to.transform;
        let linear = |m: orca_geometry::Transformation| m.matrix.map(|row| [row[0], row[1], row[2]]);
        let same = source.input_file == object.input_file
            && linear(from.transform)
                .iter()
                .flatten()
                .zip(linear(to).iter().flatten())
                .all(|(a, b)| (a - b).abs() <= 1e-12 * a.abs().max(b.abs()).max(1.));
        for _ in 0..times {
            let mut volumes = source.duplicate().volumes;
            if !same {
                // Several parts keep their places to each other.
                let mut all = orca_geometry::BoundingBoxf3::default();
                for v in &volumes {
                    let mut own = orca_geometry::BoundingBoxf3::default();
                    v.mesh.vertices().iter().for_each(|p| own.merge(p.map(f64::from)));
                    for k in 0..8 {
                        let corner = std::array::from_fn(|a| if k >> a & 1 == 0 { own.min[a] } else { own.max[a] });
                        all.merge(v.transform.transform_point(corner));
                    }
                }
                let b = object.instance_bounding_box(&object.instances[0], false);
                let corner = [b.max[0], b.min[1], b.min[2]];
                let place = to.offset();
                let mut base = to;
                base.set_offset([0.; 3]);
                let beside = base
                    .inverse()
                    .transform_point(std::array::from_fn(|k| corner[k] + (all.max[k] - all.min[k]) / 2. - place[k]));
                for v in &mut volumes {
                    let own = v.transform.offset();
                    v.transform
                        .set_offset(std::array::from_fn(|k| own[k] - (all.min[k] + all.max[k]) / 2. + beside[k]));
                }
            }
            self.focus = volumes.first().map(|v| v.id);
            self.also = (self.focus, volumes.iter().map(|v| v.id).collect());
            object.volumes.append(&mut volumes);
        }
        Ok(())
    }
}

/// The question how many copies to make.
pub(super) struct Form {
    count: usize,
    arrange: bool,
    fresh: bool,
}
impl App {
    pub(super) fn ask_clone(&mut self) {
        self.cloning = Some(Form { count: 1, arrange: self.desktop.flag("auto_arrange"), fresh: true });
    }
    pub(super) fn clone_dialog(&mut self, ctx: &Context) {
        let Some(mut form) = self.cloning.take() else { return };
        let (mut go, mut fill) = (false, false);
        let answer = Modal::new(Id::new("clone")).show(ctx, |ui| {
            ui.set_width(330.);
            crate::controls::title(ui, self.tr("Clone"));
            Grid::new("clone options").num_columns(2).spacing([20., 8.]).show(ui, |ui| {
                ui.label(self.tr("Number of copies:"));
                let field = ui.add(DragValue::new(&mut form.count).range(1..=1000).speed(0.1));
                if std::mem::take(&mut form.fresh) {
                    field.request_focus();
                }
                go = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                ui.end_row();
                ui.label(format!("{}:", self.tr("Auto arrange plate after cloning")));
                crate::controls::tick(ui, &mut form.arrange, "");
                ui.end_row();
            });
            crate::controls::answers(ui, |ui| {
                let button = crate::controls::main(ui, self.editor.enabled("fill_instances"), self.tr("Fill"));
                fill = button.tip(self.tr("Fill bed with instances")).clicked();
                go |= crate::controls::other(ui, true, self.tr("OK")).clicked();
                crate::controls::other(ui, true, self.tr("Cancel")).clicked()
            })
        });
        if fill {
            self.action("fill_instances", ctx);
        } else if go {
            if let Err(e) = self.editor.clone_selected(form.count) {
                self.message = e;
            } else {
                self.view = None;
                if form.arrange {
                    self.action("arrange_plate", ctx);
                }
            }
        } else if !answer.inner && !answer.should_close() {
            self.cloning = Some(form);
        }
    }
}

#[test]
fn copies_go_to_the_nearest_free_cell() -> Result<(), String> {
    let mut e = Editor::default();
    let mut o = ModelObject::default();
    o.add_volume(orca_mesh::its_make_cube(20., 20., 20.), orca_model::ModelVolumeType::ModelPart);
    let mut place = orca_geometry::Transformation::default();
    place.set_offset([90., 90., 0.]);
    o.add_instance(place);
    e.edit(|s| {
        s.model.objects.push(o);
        s.selected = [0].into();
        Ok(())
    })?;
    e.clone_selected(1)?;
    let place = |e: &Editor, i: usize| e.scene.model.objects[i].instances[0].transform.offset();
    // One step of the grid is the size of the object and one millimeter..
    assert_eq!((place(&e, 1), e.scene.selected.clone()), ([69., 90., 0.], [1].into()));
    assert_ne!(e.scene.model.objects[0].id, e.scene.model.objects[1].id);
    // The original: the cell of the source is not covered by the other object.
    e.clone_selected(2)?;
    assert_eq!((place(&e, 2), place(&e, 3)), ([69., 90., 0.], [69., 90., 0.]));
    e.command("undo")?;
    assert_eq!(e.scene.model.objects.len(), 2);
    // A part stays where it is in its own object and goes beside a foreign one.
    let part = |e: &mut Editor, i: usize| {
        e.scene.selected = [i].into();
        e.scene.focus = Some(e.scene.model.objects[i].volumes[0].id);
    };
    part(&mut e, 0);
    e.command("copy")?;
    e.command("paste")?;
    let own = &e.scene.model.objects[0].volumes;
    assert_eq!((own.len(), own[1].transform.offset()), (2, own[0].transform.offset()));
    e.scene.model.objects[1].input_file = "other.stl".into();
    part(&mut e, 1);
    e.command("paste")?;
    let foreign = &e.scene.model.objects[1].volumes[1];
    // Its center: half a cube beyond the corner.
    assert_eq!(foreign.transform.offset(), [30., 10., 10.]);
    Ok(())
}
