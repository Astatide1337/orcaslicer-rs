//! The prime tower of each plate in the Prepare view, as `GLCanvas3D::reload_scene` shows and places it.
use super::*;
use crate::scene::Scene;
use glam::{Mat4, Vec3Swizzles};
use orca_config::{DynamicConfig, Value};
use orca_geometry::{EPSILON, ExPolygon, Join, Polygon, Scale, offset_polygon, triangulate_expolygons_2f};
use orca_wipetower::{Footprint, outline, resolve_type};

const KEYS: [&str; 2] = ["wipe_tower_x", "wipe_tower_y"];
const BRIM_HEIGHT: f32 = 0.2;

/// A tower for the window. The outline is that of the first layer with the brim.
#[derive(Clone, PartialEq)]
pub struct Tower {
    pub size: [f32; 3],
    brim: Option<Polygon>,
    pub low: [f64; 2],
    pub high: [f64; 2],
    scale: Scale,
    /// Slots of the filaments on the plate, from 1.
    pub filaments: Vec<i32>,
    angle: f32,
    /// The shape that slicing gave it, in place of the estimate.
    real: Option<std::sync::Arc<Vec<[Vec3; 3]>>>,
}

/// A place that a tower could not keep.
pub struct Relocated {
    plate: usize,
    onto_objects: bool,
}

impl Tower {
    fn new(c: &DynamicConfig, footprint: Footprint, filaments: Vec<i32>, scale: Scale) -> Self {
        let size = [footprint.width as f32, footprint.depth as f32, (footprint.height as f32).max(0.1)];
        let body = Footprint { width: size[0].into(), depth: size[1].into(), height: size[2].into(), ..footprint };
        let brim = (footprint.brim_width > 0.).then(|| {
            let first = outline(c, resolve_type(c), body, scale);
            let grown = offset_polygon(&first, scale.scaled(footprint.brim_width) as f32, Join::default());
            grown.into_iter().next().unwrap_or(first)
        });
        let (mut low, mut high) = ([0.; 2], [f64::from(size[0]), f64::from(size[1])]);
        for p in brim.iter().flat_map(|b| &b.points) {
            for (k, v) in [p.x, p.y].into_iter().enumerate() {
                low[k] = f64::min(low[k], scale.unscaled(v));
                high[k] = f64::max(high[k], scale.unscaled(v));
            }
        }
        let angle = c.float("wipe_tower_rotation_angle").unwrap_or_default().to_radians() as f32;
        Self { size, brim, low, high, scale, filaments, angle, real: None }
    }
    /// `GLVolumeCollection::load_real_wipe_tower_preview`
    fn show_real(&mut self, shape: &std::sync::Arc<Vec<[Vec3; 3]>>) {
        let points = || shape.iter().flatten();
        let (low, high) = (points().copied().fold(Vec3::MAX, Vec3::min), points().copied().fold(Vec3::MIN, Vec3::max));
        (self.low, self.high) = (low.xy().as_dvec2().into(), high.xy().as_dvec2().into());
        self.real = Some(shape.clone());
    }
    /// The original tests the bounding box of the sliced tower against the printable polygon.
    pub(super) fn real_outside(&self, at: Vec3, plate: &orca_plates::PartPlate) -> bool {
        use orca_geometry::{BoundingBox, Point, Safety, diff_clipped, union_ex};
        let Some(shape) = &self.real else { return false };
        let place = self.place(at);
        let mut bounds = BoundingBox::default();
        for &p in shape.iter().flatten() {
            let p = place.transform_point3(p);
            bounds.merge(Point::new_scale(plate.scale, p.x.into(), p.y.into()));
        }
        let volume = &plate.volume;
        if volume.extruders.is_empty() {
            return !diff_clipped(
                &[bounds.polygon()],
                std::slice::from_ref(&volume.polygon),
                Safety::None,
                plate.scale,
            )
            .is_empty();
        }
        let areas: Vec<_> = volume.extruders.iter().map(|e| e.polygon.clone()).collect();
        union_ex(&areas).first().is_none_or(|area| {
            !diff_clipped(&[bounds.polygon()], std::slice::from_ref(&area.contour), Safety::None, plate.scale)
                .is_empty()
        })
    }
    fn place(&self, at: Vec3) -> Mat4 {
        Mat4::from_translation(at) * Mat4::from_rotation_z(self.angle)
    }
    /// Triangles of the body, one slab per filament, and of the brim, each with its filament.
    pub fn triangles(&self, at: Vec3) -> Vec<([Vec3; 3], i32)> {
        let place = self.place(at);
        let mut out = vec![];
        let mut add = |points: [Vec3; 3], filament| out.push((points.map(|p| place.transform_point3(p)), filament));
        if let Some(shape) = &self.real {
            shape.iter().for_each(|&t| add(t, self.filaments[0]));
            return out;
        }
        let [w, d, h] = self.size;
        let depth = d / self.filaments.len() as f32;
        for (i, &filament) in self.filaments.iter().enumerate() {
            let mut slab = orca_mesh::its_make_cube(w.into(), depth.into(), h.into());
            slab.translate([0., depth * i as f32, 0.]);
            for f in slab.indices() {
                add(f.map(|v| Vec3::from(slab.vertices()[v])), filament);
            }
        }
        if let Some(brim) = &self.brim {
            let filament = self.filaments[0];
            let face = ExPolygon { contour: brim.clone(), holes: vec![] };
            for t in triangulate_expolygons_2f(&[face], false, self.scale).chunks_exact(3) {
                add([t[0], t[1], t[2]].map(|[x, y]| Vec3::new(x, y, BRIM_HEIGHT)), filament);
            }
            let side: Vec<_> = brim.points.iter().map(|p| [p.x, p.y].map(|v| self.scale.unscaled(v) as f32)).collect();
            for (i, a) in side.iter().enumerate() {
                let b = side[(i + 1) % side.len()];
                let [a0, b0] = [*a, b].map(|[x, y]| Vec3::new(x, y, 0.));
                let up = Vec3::Z * BRIM_HEIGHT;
                add([a0, b0, a0 + up], filament);
                add([b0 + up, a0 + up, b0], filament);
            }
        }
        out
    }
    /// Where a ray from `from` through `to` enters the body or the brim.
    pub fn hit(&self, at: Vec3, from: Vec3, to: Vec3) -> Option<Vec3> {
        let back = self.place(at).inverse();
        let [a, b] = [from, to].map(|p| back.transform_point3(p));
        if let Some(shape) = &self.real {
            let direction = b - a;
            let nearest = shape.iter().filter_map(|&[p, q, r]| {
                let normal = (q - p).cross(r - p);
                let steep = normal.dot(direction);
                let t = (p - a).dot(normal) / steep;
                let x = a + direction * t;
                let inside = [(p, q), (q, r), (r, p)].iter().all(|&(u, v)| (v - u).cross(x - u).dot(normal) >= 0.);
                (steep < 0. && t >= 0. && inside).then_some(t)
            });
            return nearest.reduce(f32::min).map(|t| from + (to - from) * t);
        }
        let brim = [self.low, self.high].map(|p| V2::new(p[0] as f32, p[1] as f32));
        let boxes = [(Vec3::ZERO, Vec3::from(self.size)), (brim[0].extend(0.), brim[1].extend(BRIM_HEIGHT))];
        let nearest = boxes.into_iter().filter_map(|(low, high)| {
            let step = (b - a).recip();
            let (one, two) = ((low - a) * step, (high - a) * step);
            let (enter, leave) = (one.min(two).max_element(), one.max(two).min_element());
            (enter <= leave && enter >= 0.).then_some(enter)
        });
        nearest.reduce(f32::min).map(|t| from + (to - from) * t)
    }
}

impl Scene {
    /// The corner of the tower of a plate on the bed.
    pub fn tower_place(&self, plate: usize) -> Vec3 {
        let origin = self.plates.plates[plate].origin;
        let at = |k: usize| self.config.floats(KEYS[k]).and_then(|v| v.get(plate).or(v.first())).copied();
        Vec3::new((origin[0] + at(0).unwrap_or(0.)) as f32, (origin[1] + at(1).unwrap_or(0.)) as f32, 0.)
    }
    fn put_tower(&mut self, plate: usize, at: [f64; 2]) -> Result<(), String> {
        let count = self.plates.plates.len();
        for (key, v) in KEYS.into_iter().zip(at) {
            let mut all = self.config.floats(key).unwrap_or_default().to_vec();
            all.resize(count, all.first().copied().unwrap_or_default());
            all[plate] = v;
            self.config.set(key, Value::Floats(all)).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    /// Moves a tower as far as the plate allows.
    pub fn drag_tower(&mut self, plate: usize, to: V2) -> Result<(), String> {
        let (Some(Some(tower)), Some(p)) = (self.towers.get(plate), self.plates.plates.get(plate)) else {
            return Ok(());
        };
        let to = [f64::from(to.x), f64::from(to.y)];
        let corner = |of: [f64; 2]| [to[0] + of[0], to[1] + of[1]];
        let back = p.hold_tower(corner(tower.low), corner(tower.high));
        let at = [to[0] + back[0] - p.origin[0], to[1] + back[1] - p.origin[1]];
        self.put_tower(plate, at)
    }
    /// Shows the towers of the plates that were sliced, by plate number.
    pub fn show_real_towers(&mut self, sliced: &[(usize, Vec<[[f32; 3]; 3]>)]) {
        for (number, shape) in sliced {
            let shape = shape.iter().map(|t| t.map(Vec3::from)).collect();
            self.real_towers.insert(number - 1, std::sync::Arc::new(shape));
        }
        self.apply_real_towers();
    }
    fn apply_real_towers(&mut self) {
        for (&i, shape) in &self.real_towers {
            if let Some(Some(tower)) = self.towers.get_mut(i) {
                tower.show_real(shape);
            }
        }
    }
    /// Gives plates from `first` on the usual place for a tower.
    pub fn default_towers(&mut self, first: usize, init: bool) -> Result<(), String> {
        if !KEYS.iter().all(|k| self.config.floats(k).is_some_and(|v| !v.is_empty())) {
            return Ok(());
        }
        let low = self.config.string("printer_model").is_some_and(|m| m.starts_with("Bambu Lab A2L"));
        for i in first..self.plates.plates.len() {
            self.plates.set_default_wipe_tower_pos_for_plate(&self.model, &mut self.config, i, init, low)?;
        }
        Ok(())
    }
    /// Shows a tower on the plates that print one, and moves those that no longer fit where they are.
    pub fn settle_towers(&mut self) -> Result<Vec<Relocated>, String> {
        let mut out = vec![];
        self.towers.clear();
        for i in 0..self.plates.plates.len() {
            // Without a hull there is no estimate either. The slicer reports such parts.
            let Some(t) = self.plates.prime_tower(&self.model, &self.config, i).ok().flatten() else {
                self.towers.push(None);
                continue;
            };
            let p = &self.plates.plates[i];
            let here = self.tower_place(i) - Vec3::new(p.origin[0] as f32, p.origin[1] as f32, 0.);
            let footprint = p.estimate_wipe_tower_footprint(&self.model, &self.config, 0, false)?;
            let mut filaments = p.get_extruders(&self.model, &self.config, true)?;
            if filaments.is_empty() {
                filaments.push(1);
            }
            self.towers.push(Some(Tower::new(&self.config, footprint, filaments, self.plates.shapes.scale)));
            if (0..2).any(|k| f64::from((here[k] - t.position[k] as f32).abs()) > EPSILON) {
                self.put_tower(i, [t.position[0], t.position[1]])?;
                if t.relocation.moved {
                    out.push(Relocated { plate: i, onto_objects: t.relocation.overlaps_objects });
                }
            }
        }
        self.apply_real_towers();
        Ok(out)
    }
    /// The nearest tower on a ray.
    pub fn tower_hit(&self, m: Mat4, p: V2) -> Option<(usize, Vec3)> {
        let (from, to) = ray(m, p);
        let hits = self
            .towers
            .iter()
            .enumerate()
            .filter_map(|(i, t)| Some((i, t.as_ref()?.hit(self.tower_place(i), from, to)?)));
        hits.min_by(|a, b| a.1.distance_squared(from).total_cmp(&b.1.distance_squared(from)))
    }
}

/// What the left button holds on to in the Prepare view.
#[derive(Clone, Copy)]
pub(super) enum Held {
    Parts,
    Tower(usize, Vec3),
}
#[derive(Clone, Copy)]
pub(super) struct Drag {
    held: Held,
    start: Vec3,
    last: Vec3,
}

/// Two points under the pointer. The far end of a perspective view has no place of its own.
pub(crate) fn ray(m: Mat4, p: V2) -> (Vec3, Vec3) {
    let back = m.inverse();
    (back.project_point3(p.extend(0.)), back.project_point3(p.extend(0.5)))
}

/// Where the pointer leads a point that was grabbed at `start`: on its height, or across the view from the side.
fn follow(m: Mat4, p: V2, start: Vec3) -> Option<Vec3> {
    let direction = |p| {
        let (a, b) = ray(m, p);
        (a, (b - a).normalize_or_zero())
    };
    let ((a, ray), (_, forward)) = (direction(p), direction(V2::ZERO));
    let normal = if forward.z.abs() < 1e-4 { forward } else { Vec3::Z };
    let along = ray.dot(normal);
    (along.abs() > 1e-6).then(|| a + ray * ((start - a).dot(normal) / along))
}

impl App {
    /// Moves what the left button took hold of. Says whether it did, so that the view stays.
    pub(super) fn drag_parts(&mut self, ui: &Ui, r: &Response, m: Mat4) -> bool {
        let rect = r.rect;
        let at = |pos: Pos2| {
            let p = (pos - rect.center()) / rect.size();
            V2::new(2. * p.x, -2. * p.y)
        };
        if r.drag_started_by(PointerButton::Primary)
            && let Some(p) = ui.input(|i| i.pointer.press_origin()).map(at)
        {
            let scene = &mut self.editor.scene;
            let part = painting::hit(scene, m, p);
            let depth = |v: Vec3| m.project_point3(v).z;
            let tower = scene.tower_hit(m, p).filter(|t| part.is_none_or(|h| depth(t.1) < depth(h.world)));
            self.prepare.drag = if let Some((i, start)) = tower {
                Some(Drag { held: Held::Tower(i, scene.tower_place(i)), start, last: start })
            } else {
                part.map(|hit| {
                    let o = &scene.model.objects[hit.object];
                    // A selected part moves on its own, and its object when another part is grabbed.
                    let parts = o.volumes.iter().any(|v| scene.picks(v.id));
                    if !scene.selected.contains(&hit.object) || parts && !scene.picks(o.volumes[hit.volume].id) {
                        scene.focus = (o.instances.len() > 1).then_some(o.instances[hit.instance].id);
                        scene.selected = [hit.object].into();
                    }
                    Drag { held: Held::Parts, start: hit.world, last: hit.world }
                })
            };
        }
        if !r.dragged_by(PointerButton::Primary) {
            self.prepare.drag = None;
        }
        let Some(mut drag) = self.prepare.drag else { return false };
        if let Some(to) = r.interact_pointer_pos().and_then(|pos| follow(m, at(pos), drag.start))
            && to != drag.last
        {
            // What is only moved keeps the sliced towers.
            let real = self.editor.scene.real_towers.clone();
            let result = self.editor.stroke(true, |s| match drag.held {
                Held::Tower(plate, place) => s.drag_tower(plate, (place + to - drag.start).xy()),
                Held::Parts => {
                    let by = to - drag.last;
                    if let Some(places) = s.places() {
                        s.translate(&places, by.as_dvec3(), manipulation::Space::World);
                    }
                    Ok(())
                }
            });
            self.editor.scene.real_towers = real;
            self.editor.scene.apply_real_towers();
            drag.last = to;
            self.prepare.drag = Some(drag);
            if let Err(e) = result {
                self.message = e;
            }
        }
        true
    }
    /// Says which towers moved, and keeps the places with the project settings.
    pub(super) fn tower_notices(&mut self) {
        for Relocated { plate, onto_objects } in std::mem::take(&mut self.editor.relocated) {
            let number = (plate + 1).to_string();
            if onto_objects {
                let text = self.tr("The prime tower on plate %1% no longer fits where it was placed. There is no free space left on the plate for it, so it was moved onto an object.");
                self.notices.warn(text.replace("%1%", &number));
            } else {
                let text = self.tr("The prime tower on plate %1% no longer fits where it was placed, so it was moved to free space on the plate.");
                self.notices.regular(text.replace("%1%", &number));
            }
        }
        let c = &self.editor.scene.config;
        if let Some(b) = &mut self.settings.bundle {
            for key in KEYS {
                if let Some(v) = c.floats(key)
                    && b.project_config.floats(key) != Some(v)
                {
                    b.project_config.insert(key, Value::Floats(v.to_vec()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Editor;

    fn editor() -> Editor {
        let mut e = Editor::default();
        e.scene.config.set("enable_prime_tower", Value::Bool(true)).unwrap();
        let colors = ["#FF0000", "#0000FF"].map(String::from).to_vec();
        e.scene.config.insert("filament_colour", Value::Strings(colors));
        let path = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        for _ in 0..2 {
            e.load(path).unwrap();
        }
        e
    }
    fn places(e: &Editor) -> Vec<[f64; 2]> {
        let [x, y] = KEYS.map(|k| e.scene.config.floats(k).unwrap());
        x.iter().zip(y).map(|(&x, &y)| [x, y]).collect()
    }

    #[test]
    fn startup_tower_uses_the_empty_bed_until_it_is_needed() {
        // The initial MyKlipper 0.6 nozzle window estimates two generic filaments.
        let mut e = Editor::default();
        let mut ctx = orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
        e.scene
            .config
            .load_json(
                br#"{
                "printer_model":"Generic Klipper Printer",
                "nozzle_diameter":["0.6"],
                "layer_height":"0.2",
                "initial_layer_print_height":"0.2",
                "enable_prime_tower":"1",
                "single_extruder_multi_material":"1",
                "purge_in_prime_tower":"1",
                "wipe_tower_type":"type2",
                "wipe_tower_wall_type":"rib",
                "wipe_tower_rib_width":"8",
                "prime_tower_brim_width":"3",
                "filament_minimal_purge_on_wipe_tower":["15"],
                "flush_volumes_matrix":["0"]
            }"#,
                &mut ctx,
                true,
            )
            .unwrap();
        e.scene.initialize_bed().unwrap();
        let initial = places(&e)[0];
        assert_eq!(initial.map(|v| format!("{v:.4}")), ["-30.6693"; 2]);
        let path = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        for _ in 0..2 {
            e.load(path).unwrap();
        }
        assert_eq!(places(&e)[0], initial);
        e.edit(|s| {
            s.config.insert("filament_colour", Value::Strings(vec!["#26A69A".into(); 2]));
            s.model.objects[0].config.insert("extruder", Value::Int(2));
            Ok(())
        })
        .unwrap();
        assert!(e.scene.towers[0].is_some());
        assert!(places(&e)[0].iter().all(|&v| v > 0.));
    }

    #[test]
    fn a_sliced_tower_replaces_its_estimate_until_something_changes() {
        let mut e = editor();
        e.edit(|s| {
            s.model.objects[0].config.insert("extruder", Value::Int(2));
            Ok(())
        })
        .unwrap();
        // A wedge that is wider than the estimate.
        let point = |x, y, z| [x, y, z];
        let shape = vec![
            [point(-9., -9., 30.), point(90., -9., 30.), point(-9., 90., 30.)],
            [point(-9., -9., 0.), point(-9., 90., 0.), point(90., -9., 0.)],
        ];
        e.scene.show_real_towers(&[(1, shape.clone())]);
        let tower = e.scene.towers[0].clone().unwrap();
        let at = e.scene.tower_place(0);
        assert_eq!(tower.triangles(at).len(), 2);
        assert_eq!((tower.low, tower.high), ([-9.; 2], [90.; 2]));
        let down = |x, y| tower.hit(at, at + Vec3::new(x, y, 100.), at + Vec3::new(x, y, 99.));
        assert!((down(60., 5.).unwrap().z - 30.).abs() < 1e-3);
        assert!(down(60., 60.).is_none());
        e.edit(|s| {
            s.model.objects[1].config.insert("wall_loops", Value::Int(4));
            Ok(())
        })
        .unwrap();
        assert!(e.scene.towers[0].as_ref().unwrap().real.is_none());
        e.command("undo").unwrap();
        assert!(e.scene.towers[0].as_ref().unwrap().real.is_some());
    }
    #[test]
    fn towers_follow_the_filaments_of_a_plate() {
        let mut e = editor();
        assert!(e.scene.towers.iter().all(Option::is_none));
        e.edit(|s| {
            s.model.objects[0].config.insert("extruder", Value::Int(2));
            Ok(())
        })
        .unwrap();
        let tower = e.scene.towers[0].clone().expect("two filaments");
        assert_eq!(tower.filaments, [1, 2]);
        let origin = e.scene.tower_place(0);
        // The view finds it.
        let camera = camera::Camera::default();
        let m = camera.matrix(V2::new(800., 600.));
        let middle = m.project_point3(origin + Vec3::new(5., 5., 10.)).truncate();
        assert_eq!(e.scene.tower_hit(m, middle).map(|h| h.0), Some(0));
        assert!(e.scene.tower_hit(m, V2::new(0.9, 0.9)).is_none());
        let low = tower.triangles(origin).into_iter().flat_map(|t| t.0).fold(Vec3::MAX, Vec3::min);
        assert!((low.x - origin.x - tower.low[0] as f32).abs() < 1e-3 && tower.low[0] < 0., "{low} {origin}");
        // A new plate gets a place of its own, which goes away with the plate.
        let before = places(&e);
        e.command("add_plate").unwrap();
        assert_eq!(places(&e).len(), 2);
        assert_eq!(e.scene.towers.len(), 2);
        assert!(e.scene.towers[1].is_none());
        e.command("delete_plate").unwrap();
        assert_eq!(places(&e)[..], before[..1]);
        e.edit(|s| {
            s.config.set("enable_prime_tower", Value::Bool(false)).unwrap();
            Ok(())
        })
        .unwrap();
        assert!(e.scene.towers[0].is_none());
    }

    #[test]
    fn a_dragged_tower_stays_on_the_plate() {
        let mut e = editor();
        e.edit(|s| {
            s.model.objects[0].config.insert("extruder", Value::Int(2));
            Ok(())
        })
        .unwrap();
        e.relocated.clear();
        let start = places(&e)[0];
        e.stroke(true, |s| s.drag_tower(0, V2::new(60., 70.))).unwrap();
        e.stroke(true, |s| s.drag_tower(0, V2::new(50., 80.))).unwrap();
        e.end_drag();
        assert_eq!(places(&e)[0], [50., 80.]);
        e.command("undo").unwrap();
        assert_eq!(places(&e)[0], start);
        e.stroke(true, |s| s.drag_tower(0, V2::new(-500., 900.))).unwrap();
        let tower = e.scene.towers[0].clone().unwrap();
        let [x, y] = places(&e)[0];
        let size = e.scene.plates.size;
        assert!((x + tower.low[0] - 1.).abs() < 0.01, "{x}");
        assert!((y + tower.high[1] - size[1] + 1.).abs() < 0.01, "{y}");
        e.end_drag();
        assert!((places(&e)[0][0] - x).abs() < 0.1 && e.relocated.is_empty(), "{:?} {x} {y}", places(&e));
        // A place outside the plate moves to free space, and the user hears of it once.
        e.edit(|s| s.put_tower(0, [900., 900.])).unwrap();
        assert!(matches!(e.relocated[..], [Relocated { plate: 0, onto_objects: false }]));
        assert!(places(&e)[0].iter().all(|v| (0. ..size[0]).contains(v)));
    }

    #[test]
    fn the_pointer_leads_what_it_holds() {
        let camera = camera::Camera::default();
        let m = camera.matrix(V2::new(800., 600.));
        let start = Vec3::new(20., 30., 12.);
        let p = m.project_point3(start).truncate();
        assert!((follow(m, p, start).unwrap() - start).length() < 0.05);
        let to = follow(m, p + V2::new(0.2, 0.1), start).unwrap();
        assert!((to.z - 12.).abs() < 1e-2 && (to - start).length() > 1.);
        assert!((m.project_point3(to).truncate() - p - V2::new(0.2, 0.1)).length() < 1e-3);
        // Level with the bed, it moves across the view instead.
        let mut camera = camera;
        camera.view("view_front");
        let m = camera.matrix(V2::new(800., 600.));
        let to = follow(m, m.project_point3(start).truncate() + V2::new(0.2, 0.1), start).unwrap();
        assert!((to.y - 30.).abs() < 1e-2 && to.z > 13. && to.x > 21., "{to}");
    }
}
