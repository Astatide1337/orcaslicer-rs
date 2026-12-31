//! What `EmbossJob.cpp` and the drag helpers of `SurfaceDrag.cpp` do to a text volume.
use super::scene::Scene;
use glam::{DMat3, DVec3};
use orca_geometry::Transformation;
use orca_mesh::IndexedTriangleSet;
use orca_model::{EmbossShape, ModelVolume, ModelVolumeType, ObjectId, TextConfiguration};
use std::path::PathBuf;
use std::sync::Arc;

/// The text of a new volume, `default_text` of GLGizmoEmboss.cpp.
pub(super) const DEFAULT_TEXT: &str = "Embossed text";

/// Millimetres in one step of an SVG shape at its own size, `SCALING_FACTOR`. The original counts on it when it opens
/// a project.
const SVG_UNIT: f64 = 1e-6;
/// The step of drawings that earlier versions saved, times the size that they were given.
const OLD_SVG_UNIT: f64 = 25.4 / 96_000.;

/// A point on copy `instance` of an object and the normal there, both of the world.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Spot {
    pub instance: usize,
    pub point: DVec3,
    pub normal: DVec3,
}

/// What the outlines come from.
#[derive(Clone)]
pub(super) enum Source {
    Text {
        config: TextConfiguration,
        font: PathBuf,
    },
    /// The drawing, where it was read from, the name of a new part of it, and how many times its own width and height
    /// it is in the world.
    Svg {
        name: String,
        path: PathBuf,
        data: Arc<[u8]>,
        factor: [f64; 2],
    },
}

/// Everything that shapes a text or SVG volume.
#[derive(Clone)]
pub(super) struct Settings {
    pub source: Source,
    pub depth: f64,
    pub surface: bool,
}

pub(super) fn find(scene: &Scene, id: ObjectId) -> Option<(usize, usize)> {
    scene.model.objects.iter().enumerate().find_map(|(i, o)| Some((i, o.volumes.iter().position(|v| v.id == id)?)))
}

/// Where the volume was before it was saved, which moves the middle of the mesh to the origin.
pub(super) fn placed(v: &ModelVolume) -> Transformation {
    match v.emboss_shape.as_ref().and_then(|e| e.fix_3mf_transform) {
        Some(fix) => v.transform.compose(fix.inverse()),
        None => v.transform,
    }
}

/// Moves a volume that keeps its mesh, `selection_transform`.
pub(super) fn place(v: &mut ModelVolume, to: Transformation) {
    let fix = v.emboss_shape.as_ref().and_then(|e| e.fix_3mf_transform);
    v.transform = fix.map_or(to, |fix| to.compose(fix));
}

pub(super) fn scaling([x, y, z]: [f64; 3]) -> Transformation {
    Transformation::from_linear([[x, 0., 0.], [0., y, 0.], [0., 0., z]])
}

/// `has_reflection`
pub(crate) fn mirrored(t: Transformation) -> bool {
    axis(t, 0).cross(axis(t, 1)).dot(axis(t, 2)) < 0.
}

/// How many times its own width and height a drawing is, `GLGizmoSVG::calculate_scale`.
pub(super) fn svg_factor(world: Transformation, scale: f64) -> [f64; 2] {
    let old = if scale > 2e-5 { scale / OLD_SVG_UNIT } else { 1. };
    [0, 1].map(|k| axis(world, k).length() * old)
}

/// The outlines of a drawing around their middle, fine enough for `size` times its own size.
pub(super) fn svg_outlines(data: &[u8], size: f64) -> Result<Vec<orca_geometry::ExPolygon>, String> {
    // `get_tesselation_tolerance`: the square of 0.1 mm.
    let tolerance = (0.1 / SVG_UNIT / size.max(1e-4)).powi(2) as f32;
    let scale = 25.4 / 96. / SVG_UNIT;
    let paths = orca_edit::emboss::svg_polygons(data, scale, tolerance, |_| crate::edit_worker::progress(0, 0))?;
    let mut paths = orca_geometry::union_ex(&paths);
    let points = || paths.iter().flat_map(|p| &p.contour.points);
    let range =
        |axis: fn(&orca_geometry::Point) -> i64| Some((points().map(axis).min()? + points().map(axis).max()?) / 2);
    let (Some(x), Some(y)) = (range(|p| p.x), range(|p| p.y)) else { return Err("No filled outlines".into()) };
    for p in &mut paths {
        for ring in std::iter::once(&mut p.contour).chain(&mut p.holes) {
            for point in &mut ring.points {
                (point.x, point.y) = (point.x - x, point.y - y);
            }
        }
    }
    Ok(paths)
}

/// The width and height a drawing has at its own size, in millimetres.
pub(super) fn svg_size(data: &[u8]) -> Result<[f64; 2], String> {
    let paths = svg_outlines(data, 10.)?;
    let points = || paths.iter().flat_map(|p| &p.contour.points);
    let span = |axis: fn(&orca_geometry::Point) -> i64| {
        (points().map(axis).max().unwrap_or(0) - points().map(axis).min().unwrap_or(0)) as f64 * SVG_UNIT
    };
    Ok([span(|p| p.x), span(|p| p.y)])
}

/// The outlines of the letters around the origin of their alignment, and millimetres per step.
fn outlines(source: &Source) -> Result<(Vec<orca_geometry::ExPolygon>, f64), String> {
    match source {
        Source::Text { config, font } => {
            let bytes = std::fs::read(font).map_err(|e| e.to_string())?;
            let glyphs = orca_edit::emboss::layout_text(
                &bytes,
                &config.text,
                config.size_in_mm,
                &config.properties,
                crate::edit_worker::progress,
            )?;
            let paths = glyphs.into_iter().flat_map(|g| g.shape).collect::<Vec<_>>();
            if paths.is_empty() {
                return Err("No printable characters".into());
            }
            let index = config.properties.collection_number.unwrap_or(0);
            Ok((paths, orca_edit::emboss::text_scale_at(&bytes, config.size_in_mm, index)?))
        }
        Source::Svg { data, factor, .. } => {
            // The size is in the place of the volume.
            Ok((svg_outlines(data, factor[0].max(factor[1]))?, SVG_UNIT))
        }
    }
}

/// The volume, and what is stored with it.
fn shape(
    settings: &Settings,
    base: &IndexedTriangleSet,
    negative: bool,
) -> Result<(IndexedTriangleSet, EmbossShape), String> {
    let (paths, scale) = outlines(&settings.source)?;
    let mesh = if settings.surface {
        if base.indices().is_empty() {
            return Err("No base mesh".into());
        }
        orca_edit::emboss::surface::cut_surface(&paths, scale, [0., 0.], base, crate::edit_worker::progress)?
            .model(settings.depth as f32, negative)?
    } else {
        let mut t = Transformation::default();
        t.set_scaling_factor([scale, scale, 1.]);
        t.set_offset([0., 0., if negative { -settings.depth } else { 0. }]);
        orca_edit::emboss::polygons_to_model(&paths, t, [0., 0., settings.depth], crate::edit_worker::progress)?
    };
    let stored = EmbossShape {
        scale,
        depth: settings.depth,
        use_surface: settings.surface,
        final_shape: paths,
        ..Default::default()
    };
    Ok((mesh, stored))
}

/// The other parts of the object, seen from the volume.
fn base(scene: &Scene, i: usize, skip: Option<usize>, volume: Transformation) -> IndexedTriangleSet {
    let mut object = scene.model.objects[i].clone();
    if let Some(j) = skip {
        object.volumes.remove(j);
    }
    let mut base = object.raw_mesh();
    base.transform(volume.inverse(), true);
    base
}

/// A frame at `origin` whose Z looks out of the surface and whose Y is up, `calc_up`.
pub(super) fn frame(origin: DVec3, normal: DVec3) -> Transformation {
    let z = normal.try_normalize().unwrap_or(DVec3::Z);
    let up = suggested_up(z);
    let y = (up - z * up.dot(z)).normalize();
    let x = y.cross(z);
    let m = DMat3::from_cols(x, y, z).transpose().to_cols_array_2d();
    let mut t = Transformation::from_linear(m);
    t.set_offset(origin.to_array());
    t
}

fn suggested_up(normal: DVec3) -> DVec3 {
    if normal.z.abs() > 0.9 { DVec3::Y } else { DVec3::Z }
}

pub(super) fn axis(t: Transformation, k: usize) -> DVec3 {
    let m = t.linear();
    DVec3::new(m[0][k], m[1][k], m[2][k])
}

/// The clockwise turn of the text about its normal, in degrees.
pub(super) fn angle(world: Transformation) -> f32 {
    let z = axis(world, 2).normalize_or_zero();
    let up = suggested_up(z);
    let up = (up - z * up.dot(z)).normalize_or_zero();
    let y = axis(world, 1).normalize_or_zero();
    let ccw = up.cross(y).dot(z).atan2(up.dot(y));
    let degrees = -ccw.to_degrees() as f32;
    if degrees.abs() < 1e-4 { 0. } else { degrees }
}

/// Turns the volume clockwise in the world, about its own Z. That is also right for one that is mirrored or stretched.
pub(super) fn turn(volume: &mut Transformation, instance: Transformation, degrees: f32) {
    let normal = axis(instance.compose(*volume), 2).normalize_or(DVec3::Z);
    let turn = DMat3::from_axis_angle(normal, -f64::from(degrees).to_radians());
    let turn = Transformation::from_linear(turn.transpose().to_cols_array_2d());
    let instance = instance.without_offset();
    let offset = volume.offset();
    *volume = instance.inverse().compose(turn).compose(instance).compose(volume.without_offset());
    volume.set_offset(offset);
}

/// Moves the volume along its own Z.
pub(super) fn lift(volume: &mut Transformation, by: f64) {
    let mut t = Transformation::default();
    t.set_offset([0., 0., by]);
    *volume = volume.compose(t);
}

/// How far the origin of the text is above the surface under it, `calc_distance`.
pub(super) fn distance(scene: &Scene, i: usize, j: usize) -> Option<f32> {
    let mesh = base(scene, i, Some(j), placed(&scene.model.objects[i].volumes[j]));
    let mut nearest: Option<f64> = None;
    for f in mesh.indices() {
        let [a, b, c] = f.map(|k| glam::Vec3::from(mesh.vertices()[k]).as_dvec3());
        let (u, v) = ((b - a).truncate(), (c - a).truncate());
        let d = u.perp_dot(v);
        if d.abs() < 1e-12 {
            continue;
        }
        let w = -a.truncate();
        let (s, t) = (w.perp_dot(v) / d, u.perp_dot(w) / d);
        if s < -1e-9 || t < -1e-9 || s + t > 1. + 1e-9 {
            continue;
        }
        let z = a.z + s * (b.z - a.z) + t * (c.z - a.z);
        if nearest.is_none_or(|n| z.abs() < n.abs()) {
            nearest = Some(z);
        }
    }
    nearest.map(|z| -z as f32).filter(|d| d.abs() > 1e-4)
}

/// Where a new text goes on an object when nothing was clicked: the middle of its top.
pub(super) fn top(scene: &Scene, i: usize) -> Spot {
    let o = &scene.model.objects[i];
    let b = o.instance_bounding_box(&o.instances[0], false);
    let [x, y, _] = b.center();
    Spot { instance: 0, point: DVec3::new(x, y, b.max[2]), normal: DVec3::Z }
}

fn name(settings: &Settings) -> String {
    match &settings.source {
        Source::Text { config, .. } => config.text.clone(),
        Source::Svg { name, .. } => name.clone(),
    }
}

fn set(v: &mut ModelVolume, settings: &Settings, mut stored: EmbossShape) {
    // A drawing that is made again keeps the name of its part.
    if v.name.is_empty() || matches!(settings.source, Source::Text { .. }) {
        v.name = name(settings);
    }
    match &settings.source {
        Source::Text { config, .. } => v.text_configuration = Some(config.clone()),
        Source::Svg { path, data, .. } => {
            stored.svg_file = Some(orca_model::SvgFile {
                path: path.to_string_lossy().into_owned(),
                path_in_3mf: format!("3D/emboss-{}.svg", v.id.0),
                file_data: Some(data.clone()),
            });
        }
    }
    v.emboss_shape = Some(stored);
}

/// Adds a part to object `i` at a point of one of its copies.
pub(super) fn add_part(
    scene: &mut Scene,
    i: usize,
    kind: ModelVolumeType,
    at: Spot,
    settings: &Settings,
) -> Result<ObjectId, String> {
    let instance = scene.model.objects[i].instances[at.instance].transform;
    let volume = instance.inverse().compose(frame(at.point, at.normal));
    let base = base(scene, i, None, volume);
    let (mesh, stored) = shape(settings, &base, kind == ModelVolumeType::NegativeVolume)?;
    let v = scene.model.objects[i].add_shared_volume(Arc::new(mesh), kind);
    v.transform = volume;
    set(v, settings, stored);
    Ok(v.id)
}

/// A new object that is only the text, at a point of the bed.
pub(super) fn add_object(scene: &mut Scene, position: [f64; 3], settings: &Settings) -> Result<ObjectId, String> {
    let flat = Settings { surface: false, ..settings.clone() };
    let (mesh, stored) = shape(&flat, &IndexedTriangleSet::default(), false)?;
    let object = scene.model.add_object();
    object.add_instance(Default::default());
    let v = object.add_shared_volume(Arc::new(mesh), ModelVolumeType::ModelPart);
    set(v, settings, stored);
    let id = v.id;
    object.name = name(settings);
    object.center_around_origin(false);
    object.instances[0].transform.set_offset(position);
    object.ensure_on_bed(false);
    scene.start_assembly();
    scene.selected = [scene.model.objects.len() - 1].into();
    scene.focus = None;
    Ok(id)
}

/// Makes the volume again with new settings or a new type, where it is.
fn update(scene: &mut Scene, id: ObjectId, kind: ModelVolumeType, settings: &Settings) -> Result<(), String> {
    let (i, j) = find(scene, id).ok_or("No editable volume")?;
    let only = !scene.model.objects[i].volumes.iter().enumerate().any(|(k, v)| k != j && v.is_model_part());
    if only && (kind != ModelVolumeType::ModelPart || settings.surface) {
        return Err("No base mesh".into());
    }
    let volume = placed(&scene.model.objects[i].volumes[j]);
    let base = base(scene, i, Some(j), volume);
    let (mesh, stored) = shape(settings, &base, kind == ModelVolumeType::NegativeVolume)?;
    let object = &mut scene.model.objects[i];
    let old = object.volumes.remove(j);
    let v = object.add_shared_volume(Arc::new(mesh), kind);
    v.id = old.id;
    v.config = old.config;
    v.material_id = old.material_id;
    v.transform = volume;
    v.name = old.name;
    set(v, settings, stored);
    let v = object.volumes.pop().expect("just added");
    object.volumes.insert(j, v);
    if only {
        object.name.clone_from(&object.volumes[j].name);
        object.ensure_on_bed(false);
    }
    Ok(())
}

/// `update` after turning the volume to `degrees` and moving it between two distances from the surface. One that lay on
/// the surface is measured.
pub(super) fn remake(
    scene: &mut Scene,
    id: ObjectId,
    kind: ModelVolumeType,
    settings: &Settings,
    degrees: f32,
    [from, above]: [f32; 2],
) -> Result<(), String> {
    let (i, j) = find(scene, id).ok_or("No editable volume")?;
    let o = &scene.model.objects[i];
    let v = &o.volumes[j];
    let stored = v.emboss_shape.as_ref();
    let instance = o.instances[0].transform;
    let mut volume = placed(v);
    let world = instance.compose(volume);
    if let Source::Svg { factor, .. } = &settings.source {
        let [x, y] = [0, 1].map(|k| factor[k] / axis(world, k).length().max(f64::EPSILON));
        if (x - 1.).abs().max((y - 1.).abs()) > 1e-6 {
            volume = volume.compose(scaling([x, y, 1.]));
        }
    }
    let by = degrees - angle(world);
    if by != 0. {
        turn(&mut volume, instance, by);
    }
    if !settings.surface {
        let was = stored.is_some_and(|e| e.use_surface);
        let from = if was { distance(scene, i, j).unwrap_or(0.) } else { from };
        if (above - from).abs() > 1e-4 {
            lift(&mut volume, f64::from(above - from));
        }
    }
    place(&mut scene.model.objects[i].volumes[j], volume);
    update(scene, id, kind, settings)
}

/// Removes a text whose letters were all taken out, `GLGizmoEmboss::close`.
pub(super) fn remove(scene: &mut Scene, id: ObjectId) -> Result<(), String> {
    let (i, j) = find(scene, id).ok_or("No editable volume")?;
    if scene.model.objects[i].volumes.len() == 1 {
        scene.model.objects.remove(i);
        scene.selected.clear();
    } else {
        scene.model.objects[i].volumes.remove(j);
    }
    scene.focus = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Editor;
    use eframe::egui::{FontDefinitions, FontFamily};
    use std::path::Path;

    fn font() -> tempfile::NamedTempFile {
        let fonts = FontDefinitions::default();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), fonts.font_data[&fonts.families[&FontFamily::Monospace][0]].font.as_ref()).unwrap();
        file
    }

    fn settings(font: &Path, text: &str, depth: f64, surface: bool) -> Settings {
        let config = TextConfiguration { text: text.into(), size_in_mm: 5., ..Default::default() };
        Settings { source: Source::Text { config, font: font.into() }, depth, surface }
    }

    fn cube() -> Result<Editor, String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        Ok(e)
    }

    fn part(e: &mut Editor, kind: ModelVolumeType, settings: &Settings) -> Result<ObjectId, String> {
        let mut id = None;
        e.edit(|s| {
            let at = top(s, 0);
            id = Some(add_part(s, 0, kind, at, settings)?);
            Ok(())
        })?;
        Ok(id.unwrap())
    }

    #[test]
    fn raised_and_engraved_text_sit_on_the_top() -> Result<(), String> {
        let font = font();
        for (kind, below) in [(ModelVolumeType::ModelPart, 0.), (ModelVolumeType::NegativeVolume, 1.)] {
            let mut e = cube()?;
            let before = e.scene.model.bounding_box_exact();
            let id = part(&mut e, kind, &settings(font.path(), "Hi", 1., false))?;
            let v = &e.scene.model.objects[0].volumes[1];
            assert_eq!((v.id, v.kind, v.name.as_str()), (id, kind, "Hi"));
            let top = e.scene.model.objects[0].volumes[0].mesh.bounds().1[2];
            let low = v.transform.offset()[2] + f64::from(v.mesh.bounds().0[2]);
            assert!((low - (f64::from(top) - below)).abs() < 1e-4, "{kind:?} {low}");
            let high = e.scene.model.bounding_box_exact().max[2];
            assert!((high - before.max[2] - (1. - below)).abs() < 1e-4);
            e.command("undo")?;
            assert_eq!(e.scene.model.bounding_box_exact(), before);
        }
        Ok(())
    }

    #[test]
    fn edited_surface_text_keeps_its_place_and_reopens() -> Result<(), String> {
        let mut e = cube()?;
        e.scene.model.objects[0].volumes[0].mesh = Arc::new(orca_mesh::its_make_sphere(15., 0.1));
        let font = font();
        let styled = |text: &str| {
            let mut s = settings(font.path(), text, 1., true);
            if let Source::Text { config, .. } = &mut s.source {
                config.properties.char_gap = Some(31);
                config.properties.line_gap = Some(-81);
            }
            s
        };
        let id = part(&mut e, ModelVolumeType::ModelPart, &styled("Hi"))?;
        let place = e.scene.model.objects[0].volumes[1].transform;
        e.edit(|s| update(s, id, ModelVolumeType::ModelPart, &styled("Hi\nII")))?;
        let v = &e.scene.model.objects[0].volumes[1];
        assert_eq!((v.id, v.transform), (id, place));
        let (lo, hi) = v.mesh.bounds();
        assert!(hi[2] - lo[2] > 1.05);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("text.3mf");
        crate::job::save_new(&path, &e.scene.project()?)?;
        let mut copy = Editor::default();
        copy.load(&path)?;
        let v = &copy.scene.model.objects[0].volumes[1];
        assert_eq!(v.text_configuration.as_ref().unwrap().text, "Hi\nII");
        assert_eq!(v.text_configuration.as_ref().unwrap().properties.char_gap, Some(31));
        assert!(v.emboss_shape.as_ref().unwrap().use_surface);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].volumes[1].text_configuration.as_ref().unwrap().text, "Hi");
        Ok(())
    }

    #[test]
    fn surface_text_is_cut_along_the_normal_of_every_side() -> Result<(), String> {
        let font = font();
        for normal in [DVec3::X, -DVec3::X, DVec3::Y, -DVec3::Y, DVec3::Z, -DVec3::Z] {
            for kind in [ModelVolumeType::ModelPart, ModelVolumeType::NegativeVolume] {
                let mut e = cube()?;
                let o = &e.scene.model.objects[0];
                let center = DVec3::from(o.instance_bounding_box(&o.instances[0], false).center());
                e.edit(|s| {
                    add_part(
                        s,
                        0,
                        kind,
                        Spot { instance: 0, point: center + normal * 10., normal },
                        &settings(font.path(), "O", 1., true),
                    )
                    .map(|_| ())
                })?;
                let v = &e.scene.model.objects[0].volumes[1];
                let (lo, hi) = v.mesh.bounds();
                let (back, front) = if kind == ModelVolumeType::ModelPart { (-0.015, 1.) } else { (-1., 0.015) };
                assert!((lo[2] - back).abs() < 1e-4 && (hi[2] - front).abs() < 1e-4, "{normal} {lo:?} {hi:?}");
                let mut edges = std::collections::HashSet::new();
                for &[a, b, c] in v.mesh.indices() {
                    for (i, j) in [(a, b), (b, c), (c, a)] {
                        assert!(edges.remove(&(j, i)) || edges.insert((i, j)));
                    }
                }
                assert!(edges.is_empty());
            }
        }
        Ok(())
    }

    #[test]
    fn a_text_alone_is_an_object_on_the_bed() -> Result<(), String> {
        let font = font();
        let mut e = Editor::default();
        let mut id = None;
        e.edit(|s| {
            id = Some(add_object(s, [88., 100., 0.], &settings(font.path(), "AB", 1., false))?);
            Ok(())
        })?;
        let id = id.unwrap();
        assert_eq!(e.scene.selected, [0].into());
        assert_eq!(e.scene.model.objects[0].volumes.len(), 1);
        let b = e.scene.model.objects[0].bounding_box_exact();
        assert_eq!((b.min[2], b.max[2], b.center()), (0., 1., [88., 100., 0.5]));
        for (kind, surface) in [(ModelVolumeType::NegativeVolume, false), (ModelVolumeType::ModelPart, true)] {
            let edit = settings(font.path(), "A", 2., surface);
            assert_eq!(e.edit(|s| update(s, id, kind, &edit)).unwrap_err(), "No base mesh");
        }
        e.edit(|s| update(s, id, ModelVolumeType::ModelPart, &settings(font.path(), "A", 2., false)))?;
        let b = e.scene.model.objects[0].bounding_box_exact();
        assert_eq!((b.min[2], b.max[2]), (0., 2.));
        e.edit(|s| remove(s, id))?;
        assert!(e.scene.model.objects.is_empty());
        e.command("undo")?;
        e.command("undo")?;
        e.command("undo")?;
        assert!(e.scene.model.objects.is_empty());
        Ok(())
    }

    #[test]
    fn rotation_and_height_above_the_surface_are_read_back() -> Result<(), String> {
        let font = font();
        let mut e = cube()?;
        part(&mut e, ModelVolumeType::ModelPart, &settings(font.path(), "A", 1., false))?;
        assert_eq!(distance(&e.scene, 0, 1), None);
        let volume = &mut e.scene.model.objects[0].volumes[1].transform;
        turn(volume, Transformation::default(), 30.);
        lift(volume, 0.5);
        assert!((angle(*volume) - 30.).abs() < 1e-3);
        assert!((distance(&e.scene, 0, 1).unwrap() - 0.5).abs() < 1e-4);
        Ok(())
    }

    fn corner(factor: [f64; 2], surface: bool) -> Settings {
        let data =
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="16"><path d="M0 0L24 0L12 16Z"/></svg>"#;
        let source =
            Source::Svg { name: "corner".into(), path: "corner.svg".into(), data: data.to_vec().into(), factor };
        Settings { source, depth: 1., surface }
    }

    #[test]
    fn curves_of_a_drawing_are_closed_and_follow_its_size() -> Result<(), String> {
        let data = br#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="60"><circle cx="37.3" cy="29.1" r="21.7"/><path fill-rule="evenodd" d="M60 10C70 10 71 31 63 41S50 20 60 10ZM61 20L64 20L63 25Z"/></svg>"#;
        let mut counts = vec![];
        for size in [1., 20.] {
            let source = Source::Svg {
                name: "curves".into(),
                path: "curves.svg".into(),
                data: data.to_vec().into(),
                factor: [size; 2],
            };
            let settings = Settings { source, depth: 1., surface: false };
            let (mesh, stored) = shape(&settings, &IndexedTriangleSet::default(), false)?;
            // `SCALING_FACTOR`, which the original expects in a project.
            assert_eq!(stored.scale, 1e-6);
            let mut edges = std::collections::HashSet::new();
            for &[a, b, c] in mesh.indices() {
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    assert!(edges.remove(&(j, i)) || edges.insert((i, j)));
                }
            }
            assert!(edges.is_empty());
            counts.push(mesh.vertices().len());
        }
        assert!(counts[0] > 40 && counts[1] > 2 * counts[0] && counts[1] < 2000, "{counts:?}");
        Ok(())
    }

    #[test]
    fn an_edited_svg_keeps_its_drawing_over_a_reload() -> Result<(), String> {
        let mut e = cube()?;
        let id = part(&mut e, ModelVolumeType::ModelPart, &corner([1., 1.], true))?;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("svg.3mf");
        crate::job::save_new(&path, &e.scene.project()?)?;
        let mut copy = Editor::default();
        copy.load(&path)?;
        let v = &copy.scene.model.objects[0].volumes[1];
        let stored = v.emboss_shape.as_ref().unwrap();
        let data = stored.svg_file.as_ref().unwrap().file_data.clone().unwrap();
        assert!(stored.use_surface && v.name == "corner");
        assert_eq!(svg_size(&data)?.map(|v| (v * 1000.).round()), [6350., 4233.]);
        let id = if v.id == id { id } else { v.id };
        let mut wide = corner([4., 2.], false);
        wide.depth = 2.;
        copy.edit(|s| remake(s, id, ModelVolumeType::NegativeVolume, &wide, 0., [0.; 2]))?;
        let v = &copy.scene.model.objects[0].volumes[1];
        assert_eq!((v.id, v.kind), (id, ModelVolumeType::NegativeVolume));
        // The size is in the place of the part, as in the original.
        let mut mesh = v.mesh.as_ref().clone();
        mesh.transform(v.transform, true);
        let (lo, hi) = mesh.bounds();
        assert!((hi[0] - lo[0] - 25.4).abs() < 0.01 && (hi[1] - lo[1] - 8.467).abs() < 0.01, "{lo:?} {hi:?}");
        copy.command("undo")?;
        assert!(copy.scene.model.objects[0].volumes[1].is_model_part());
        Ok(())
    }
}
