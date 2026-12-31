//! STEP and mesh files, placing a face on the bed and the section view.
use super::*;
use glam::{DAffine3, DQuat, DVec3, Vec3};
use orca_cad::{CadFeatureType, Import};
use std::path::Path;

/// How far PageUp and PageDown move the section plane, in millimetres.
const SECTION_STEP: f64 = 2.;

/// What the view cuts away.
#[derive(Clone, Copy)]
pub(super) struct Cut {
    pub z: f64,
    pub upper: bool,
}

impl Cut {
    pub fn plane(self) -> crate::section::Section {
        let way = if self.upper { -1. } else { 1. };
        crate::section::Section { normal: Vec3::Z * way, distance: self.z as f32 * way, ratio: 1. }
    }
    /// Whether the point is on the side that stays.
    pub fn keeps(self, p: [f64; 3]) -> bool {
        if self.upper { p[2] >= self.z } else { p[2] <= self.z }
    }
}

fn bounds(bodies: &[Body]) -> Option<[DVec3; 2]> {
    let mut points = bodies.iter().flat_map(|b| &b.vertices).map(|&p| DVec3::from(p));
    let first = points.next()?;
    Some(points.fold([first; 2], |[low, high], p| [low.min(p), high.max(p)]))
}

fn moved(body: &mut Body, by: DAffine3) {
    for v in &mut body.vertices {
        *v = by.transform_point3(DVec3::from(*v)).to_array();
    }
}

/// The turn about the middle of the body that lays a face with this normal on the bed.
pub(super) fn lay_on(body: &Body, normal: [f64; 3]) -> Option<DAffine3> {
    let [low, high] = bounds(std::slice::from_ref(body))?;
    let middle = (low + high) / 2.;
    let turn = DQuat::from_rotation_arc(DVec3::from(normal).try_normalize()?, -DVec3::Z);
    let about = DAffine3::from_translation(middle) * DAffine3::from_quat(turn) * DAffine3::from_translation(-middle);
    let mut turned = body.clone();
    moved(&mut turned, about);
    let floor = bounds(std::slice::from_ref(&turned))?[0].z;
    Some(DAffine3::from_translation(-DVec3::Z * floor) * about)
}

/// The meshes of a STEP, STL or OBJ file, each with its points in millimetres.
fn read(path: &Path) -> Result<Vec<Import>, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let mesh = |vertices: &[orca_geometry::Vec3f], triangles: &[orca_mesh::Face]| {
        let points: Vec<_> = vertices.iter().map(|p| p.map(f64::from)).collect();
        let triangles: Vec<_> = triangles.iter().map(|t| t.map(|i| i as u32)).collect();
        Import::new(&points, &triangles).map_err(str::to_owned)
    };
    match ext.as_str() {
        "step" | "stp" => {
            let model = orca_project::load_step(path).map_err(|e| e.to_string())?;
            let volumes = model.objects.iter().flat_map(|o| &o.volumes);
            volumes
                .map(|v| {
                    let points: Vec<_> =
                        v.mesh.vertices().iter().map(|&p| v.transform.transform_point_f32(p)).collect();
                    mesh(&points, v.mesh.indices())
                })
                .collect()
        }
        "stl" => {
            let file = orca_project::read_stl(path, 80).map_err(|e| e.to_string())?;
            Ok(vec![mesh(file.its().vertices(), file.its().indices())?])
        }
        "obj" => {
            let (file, _) = orca_mesh::obj::load_obj(path).map_err(|e| format!("{e:?}"))?;
            Ok(vec![mesh(file.its().vertices(), file.its().indices())?])
        }
        _ => Err("Unsupported mesh format (STL and OBJ are supported)".into()),
    }
}

impl Built {
    /// Moves the bodies that were laid on a face.
    pub(super) fn lay(&mut self, placed: &[Option<DAffine3>]) {
        if self.placed == placed {
            return;
        }
        self.placed = placed.to_vec();
        self.laid = self.bodies.clone();
        if let Ok(bodies) = &*self.bodies
            && placed.iter().any(Option::is_some)
        {
            let mut bodies = bodies.clone();
            for (body, by) in bodies.iter_mut().zip(placed) {
                if let Some(by) = by {
                    moved(body, *by);
                }
            }
            self.laid = Arc::new(Ok(bodies));
        }
    }

    /// The bodies as they lie, with the faces and edges of the bodies as they were made: the
    /// features know them by those numbers.
    pub(super) fn shapes(&self) -> Vec<(Body, orca_cad::Topology)> {
        let (Ok(bodies), Ok(laid)) = (&*self.bodies, &*self.laid) else { return vec![] };
        let mut shapes: Vec<_> = laid.iter().cloned().zip(bodies.iter().map(Body::topology)).collect();
        for ((_, topology), by) in shapes.iter_mut().zip(&self.placed) {
            let Some(by) = by else { continue };
            for face in &mut topology.faces {
                face.normal = face.normal.map(|n| by.transform_vector3(n.into()).to_array());
                face.centroid = by.transform_point3(face.centroid.into()).to_array();
            }
            for p in topology.edges.iter_mut().flat_map(|e| &mut e.points) {
                *p = by.transform_point3((*p).into()).to_array();
            }
        }
        shapes
    }
}

impl App {
    /// Adds one feature per solid of a STEP, or one for a mesh.
    pub(super) fn import_solids(&mut self, d: &Document, path: &Path) -> Result<(), String> {
        let step = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"));
        let imports = match read(path) {
            Ok(imports) if !imports.is_empty() => imports,
            Ok(_) => {
                self.design_report(Err("No solids found in STEP"));
                return Ok(());
            }
            Err(e) => {
                let text = if step {
                    self.tr("STEP import failed: %s")
                } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("obj")) {
                    self.tr("Could not read the OBJ file: %s")
                } else {
                    self.tr("Could not read the STL file")
                };
                self.design.say(text.replace("%s", &self.tr(&e)));
                self.design.failed = true;
                return Ok(());
            }
        };
        let mut next = d.clone();
        for import in &imports {
            let name = if step { "STEP".into() } else { self.tr("Mesh") };
            next.recipe.features.push(Feature {
                kind: CadFeatureType::Import,
                name: format!("{name} {}", next.recipe.features.len() + 1),
                brep: import.bytes(),
                ..Default::default()
            });
        }
        self.editor.keep_design(&next)?;
        self.design.view.stamp += 1;
        self.design.row = Some(next.recipe.features.len() - 1);
        let text = match &imports[..] {
            [only] if !step => {
                let open = only.open > 0 || only.tangled > 0;
                let faces = only.body.topology().faces.len();
                let mut text = self.tr(if open {
                    "Imported as an open shell (not watertight). Boundary edges: %d, non-manifold edges: %d, triangles: %d → faces: %d. The source mesh has holes or duplicated geometry; boolean features may fail on it"
                } else {
                    "Imported solid — triangles: %d → faces: %d, volume %.2f mm³. Pick a face or edge, then Fillet / Cut / Shell to modify"
                });
                let counts = [only.open, only.tangled];
                for n in counts.into_iter().filter(|_| open).chain([only.body.triangles.len(), faces]) {
                    text = text.replacen("%d", &n.to_string(), 1);
                }
                text.replace("%.2f", &format!("{:.2}", only.body.volume))
            }
            _ => {
                let (one, many) = (
                    "Imported %d solid — pick a face or edge, then Fillet / Cut / Shell to modify",
                    "Imported %d solids — pick a face or edge, then Fillet / Cut / Shell to modify",
                );
                let n = imports.len();
                self.cat.plural(one, many, n as u32).replace("%d", &n.to_string())
            }
        };
        self.design.say(text);
        Ok(())
    }

    pub(super) fn pick_import(&mut self, d: &Document, step: bool) -> Result<(), String> {
        let filter = if step { "*.step *.stp *.STEP *.STP" } else { "*.stl *.obj *.STL *.OBJ" };
        match crate::dialog::pick(filter)? {
            Some(path) => self.import_solids(d, &path),
            None => Ok(()),
        }
    }

    pub(super) fn export_step(&mut self, bodies: &[Body]) -> Result<(), String> {
        if bodies.is_empty() {
            let text = self.tr("Nothing to export — add a feature first");
            self.design.say(text);
            return Ok(());
        }
        let Some(path) = crate::dialog::save("model.step", "step")? else { return Ok(()) };
        let text = match std::fs::write(path, orca_cad::step_text(bodies)) {
            Ok(()) => self.tr("Exported STEP"),
            Err(e) => self.tr("STEP export failed: %s").replace("%s", &e.to_string()),
        };
        self.design.say(text);
        Ok(())
    }

    /// F: turns the body of the picked flat face so that the face lies on the bed.
    pub(super) fn place_on_face(&mut self) {
        let found = match (&self.design.solid, &self.design.shapes) {
            (pick::Solid::Face(b, f), Some(shapes)) => {
                shapes.get(*b).and_then(|(body, topology)| Some((*b, lay_on(body, topology.faces.get(*f)?.normal?)?)))
            }
            _ => None,
        };
        let Some((b, by)) = found else {
            self.design_report(Err("Click a face on the solid, then press F"));
            return;
        };
        if self.design.placed.len() <= b {
            self.design.placed.resize(b + 1, None);
        }
        let before = self.design.placed[b].unwrap_or(DAffine3::IDENTITY);
        self.design.placed[b] = Some(by * before);
        self.design.solid = Default::default();
        self.design.view.stamp += 1;
        let text = self.tr("Placed on face — body laid flat on the bed");
        self.design.say(text);
    }

    pub(super) fn toggle_section(&mut self, bodies: &[Body]) {
        let text = if self.design.section.take().is_some() {
            "Section view off"
        } else {
            let Some([low, high]) = bounds(bodies) else { return };
            // Starts at the middle and keeps the lower half.
            self.design.section = Some(Cut { z: (low.z + high.z) / 2., upper: false });
            "Section view on — hides half the model to see inside; PageUp / PageDown move the plane, Flip shows the other half"
        };
        self.design.view.stamp += 1;
        let text = self.tr(text);
        self.design.say(text);
    }

    pub(super) fn flip_section(&mut self) {
        let Some(cut) = &mut self.design.section else { return };
        cut.upper = !cut.upper;
        let text = if cut.upper {
            "Section view — showing the upper half"
        } else {
            "Section view — showing the lower half"
        };
        self.design.view.stamp += 1;
        let text = self.tr(text);
        self.design.say(text);
    }

    /// The keys of the section view; true when one was used.
    pub(super) fn section_keys(&mut self, ctx: &Context) -> bool {
        let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let Some(cut) = &mut self.design.section else { return false };
        for (key, way) in [(Key::PageUp, 1.), (Key::PageDown, -1.)] {
            if pressed(key) {
                cut.z += way * SECTION_STEP;
                self.design.view.stamp += 1;
                return true;
            }
        }
        let flip = pressed(Key::F);
        if flip {
            self.flip_section();
        }
        flip
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tetrahedron() -> Import {
        let points = [[0., 0., 5.], [10., 0., 5.], [0., 10., 5.], [0., 0., 15.]];
        Import::new(&points, &[[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]]).unwrap()
    }

    #[test]
    fn an_exported_step_and_a_mesh_come_back_the_same_size() {
        let dir = std::env::temp_dir().join(format!("orca-design-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let body = tetrahedron().body;
        let step = dir.join("model.step");
        std::fs::write(&step, orca_cad::step_text(std::slice::from_ref(&body))).unwrap();
        let obj = dir.join("model.obj");
        let mut text: String = body.vertices.iter().map(|p| format!("v {} {} {}\n", p[0], p[1], p[2])).collect();
        text.extend(body.triangles.iter().map(|t| format!("f {} {} {}\n", t[0] + 1, t[1] + 1, t[2] + 1)));
        std::fs::write(&obj, text).unwrap();
        for path in [step, obj] {
            let back = read(&path);
            let back = back.unwrap_or_else(|e| panic!("{path:?}: {e}"));
            assert_eq!((back.len(), back[0].open, back[0].tangled), (1, 0, 0), "{path:?}");
            assert!((back[0].body.volume - body.volume).abs() < 1e-3, "{path:?} {}", back[0].body.volume);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn placing_on_a_face_turns_it_down_to_the_bed() {
        let mut body = tetrahedron().body;
        let by = lay_on(&body, [-1., 0., 0.]).unwrap();
        moved(&mut body, by);
        let [low, _] = bounds(std::slice::from_ref(&body)).unwrap();
        assert!(low.z.abs() < 1e-9);
        // The three points of the face at x = 0 are now on the bed.
        assert_eq!(body.vertices.iter().filter(|p| p[2].abs() < 1e-9).count(), 3);
    }

    #[test]
    fn the_section_keeps_one_side() {
        let mut cut = Cut { z: 5., upper: false };
        assert!(cut.keeps([0., 0., 1.]) && !cut.keeps([0., 0., 9.]));
        cut.upper = true;
        assert!(cut.keeps([0., 0., 9.]) && cut.plane().distance == -5.);
    }
}
