//! Scenarios from OrcaSlicer v2.5.5, tests/fff_print/test_seam_placer.cpp.
//!
//! C++ reads one flat candidate list per layer with a range per perimeter; `Placer` keeps one `Seam` per
//! wall, so the offsets of C++ into the layer do not exist here.
//!
//! Not applicable: "Precise Seam volume changes invalidate only G-code export". `Print::apply` rebuilds its
//! objects and the caller owns each export, so there are no steps to keep or invalidate.

use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
use orca_geometry::{Point, Point3, Polygon, Polyline3, Scale, Transformation, Vec3d};
use orca_mesh::its_make_cube;
use orca_model::{FacetsAnnotation, Model, ModelVolume, ModelVolumeType, TriangleSelector};
use orca_seams::contour::{Contour, Resolver};
use orca_seams::placer::{Placer, Seam};
use orca_seams::{Candidate, Paint, Perimeter};
use orca_slicer::print::{Error, LayerRegion, Print, PrintObject};
use orca_toolpath::{ExtrusionEntity, ExtrusionEntityCollection, ExtrusionLoop, ExtrusionPath, ExtrusionRole};
use std::f64::consts::PI;

const ENFORCER: u8 = 1;
const BLOCKER: u8 = 2;
const SCALE: Scale = Scale::Standard;
const EXTERNAL: ExtrusionRole = ExtrusionRole::ExternalPerimeter;
const OVERHANG: ExtrusionRole = ExtrusionRole::OverhangPerimeter;
const INNER: ExtrusionRole = ExtrusionRole::Perimeter;
type P = [f64; 2];
type Face = [[f32; 3]; 3];

const SQUARE: [P; 4] = [[0., 0.], [20., 0.], [20., 20.], [0., 20.]];
const INSET_SQUARE: [P; 4] = [[2., 2.], [18., 2.], [18., 18.], [2., 18.]];

fn set(config: &mut DynamicConfig, key: &str, value: &str) {
    let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
    config.set_deserialize(key, value, &mut context).unwrap();
}

fn paint(volume: &mut ModelVolume, state: impl Fn(usize, Face) -> u8) {
    let states: Vec<_> = volume
        .mesh
        .indices()
        .iter()
        .enumerate()
        .map(|(i, face)| state(i, face.map(|v| volume.mesh.vertices()[v])))
        .collect();
    volume.seam_facets =
        TriangleSelector::new(&volume.mesh, &FacetsAnnotation::default()).overlay_filaments(&states).unwrap();
}

fn bounds(volume: &ModelVolume) -> ([f64; 3], [f64; 3]) {
    let (lo, hi) = volume.mesh.bounds();
    (lo.map(f64::from), hi.map(f64::from))
}

/// All three corners of the face lie at `value` on `axis`.
fn on(face: Face, axis: usize, value: f64) -> bool {
    face.iter().all(|v| (f64::from(v[axis]) - value).abs() < 1e-6)
}

struct Fixture {
    model: Model,
    print: Print,
    config: DynamicConfig,
}

impl Fixture {
    fn new() -> Self {
        Self::with(false, 0.4)
    }

    fn with(trapezoid: bool, height: f64) -> Self {
        let mut mesh = its_make_cube(20., 20., height);
        if trapezoid {
            // Opposite painted sides have deliberately different lengths: 20 mm and 6 mm.
            let mut vertices = mesh.vertices().to_vec();
            for v in &mut vertices {
                if v[1] == 20. {
                    v[0] = 7. + 0.3 * v[0];
                }
            }
            mesh = orca_mesh::IndexedTriangleSet::new(vertices, mesh.indices().to_vec()).unwrap();
        }
        let mut config = DynamicConfig::full_print_config();
        for (key, value) in [
            ("seam_position", "back"),
            ("layer_height", "0.2"),
            ("initial_layer_print_height", "0.2"),
            ("outer_wall_line_width", "0.4"),
            ("initial_layer_line_width", "0.4"),
            ("wall_loops", "1"),
            ("raft_layers", "0"),
        ] {
            set(&mut config, key, value);
        }
        let mut model = Model::default();
        let object = model.add_object();
        object.name = "object.stl".into();
        object.add_volume(mesh, ModelVolumeType::ModelPart);
        object.add_instance(Default::default());
        object.ensure_on_bed(false);
        let mut fixture = Self { model, print: Print::default(), config };
        fixture.apply();
        fixture
    }

    fn apply(&mut self) {
        self.print.apply(self.model.clone(), self.config.clone()).unwrap();
    }

    fn part(&mut self) -> &mut ModelVolume {
        &mut self.model.objects[0].volumes[0]
    }

    fn add_helper(&mut self, size: [f64; 3], kind: ModelVolumeType) -> &mut ModelVolume {
        self.model.objects[0].add_volume(its_make_cube(size[0], size[1], size[2]), kind)
    }

    /// The point of the part at `local` from its lowest corner, in model coordinates.
    fn in_model(&self, local: Vec3d) -> Vec3d {
        let volume = &self.model.objects[0].volumes[0];
        let (lo, _) = bounds(volume);
        volume.transform.transform_point(std::array::from_fn(|i| lo[i] + local[i]))
    }

    /// Paints the two faces at the lowest and the highest y, or all of them.
    fn paint_sides(&mut self, all: bool) {
        let (lo, hi) = bounds(self.part());
        paint(self.part(), |_, f| if all || on(f, 1, lo[1]) || on(f, 1, hi[1]) { ENFORCER } else { 0 });
        self.apply();
    }

    /// Paints the face at the lowest y only.
    fn paint_front(&mut self, state: u8) {
        let (lo, _) = bounds(self.part());
        paint(self.part(), |_, f| if on(f, 1, lo[1]) { state } else { 0 });
        self.apply();
    }

    /// Real layers and regions are enough: each test supplies its own perimeter loops.
    fn prepare(&mut self) {
        assert_eq!(self.print.objects.len(), 1);
        self.print.objects[0].slice(&self.print.settings).unwrap();
        assert!(!self.print.objects[0].layers[0].regions.is_empty());
    }

    fn object(&self) -> &PrintObject {
        &self.print.objects[0]
    }

    fn points(&self, xy: &[P]) -> Vec<Point> {
        let volume = &self.object().model.volumes[0];
        let transform: Transformation = self.object().trafo_centered(SCALE).compose(volume.transform);
        let (lo, _) = bounds(volume);
        xy.iter()
            .map(|&[x, y]| {
                let [x, y, _] = transform.transform_point([lo[0] + x, lo[1] + y, lo[2] + 0.2]);
                Point::new((x / SCALE.unscaled(1)).round() as _, (y / SCALE.unscaled(1)).round() as _)
            })
            .collect()
    }

    fn region(&mut self, layer: usize) -> &mut LayerRegion {
        &mut self.print.objects[0].layers[layer].regions[0]
    }

    fn clear_first_layer(&mut self) {
        for region in &mut self.print.objects[0].layers[0].regions {
            region.perimeters.entities.clear();
        }
    }

    /// Injects an external loop while the real layer, region and paint queries stay.
    fn append(&mut self, layer: usize, points: Vec<Point>) {
        let entity = ExtrusionEntity::Loop(make_loop(points, EXTERNAL, -1, false));
        self.region(layer).perimeters.entities.push(entity);
    }

    /// Puts one external loop through `outline(layer)` in the first layer only, after clearing it.
    fn first_loop(&mut self, xy: &[P]) {
        self.clear_first_layer();
        let points = self.points(xy);
        self.append(0, points);
    }

    fn loops_on_every_layer(&mut self, outline: impl Fn(&Self, usize) -> Vec<Point>) {
        for i in 0..self.object().layers.len() {
            for region in &mut self.print.objects[0].layers[i].regions {
                region.perimeters.entities.clear();
            }
            let points = outline(self, i);
            self.append(i, points);
        }
    }

    fn same_loop(&mut self, xy: &[P]) {
        self.loops_on_every_layer(|f, _| f.points(xy));
    }

    fn placer(&self) -> Placer {
        Placer::new(self.object(), &self.print.settings).unwrap()
    }
}

/// A wall loop of the role, as one path or one path per edge; `inset_idx` as the perimeter generators set it.
fn make_loop(mut points: Vec<Point>, role: ExtrusionRole, inset_idx: i32, separate: bool) -> ExtrusionLoop {
    assert!(points.len() >= 3);
    points.push(points[0]);
    let path = |points: &[Point]| {
        let line =
            Polyline3 { points: points.iter().map(|p| Point3::new(p.x, p.y, 0)).collect(), ..Default::default() };
        ExtrusionPath::new(line, role, 0.08, 0.4, 0.2)
    };
    let paths = if separate { points.windows(2).map(path).collect() } else { vec![path(&points)] };
    ExtrusionLoop { paths, inset_idx, ..Default::default() }
}

fn first_point(l: &ExtrusionLoop) -> P {
    let p = l.paths[0].polyline.points[0];
    [SCALE.unscaled(p.x), SCALE.unscaled(p.y)]
}

fn xy(p: Point) -> P {
    [SCALE.unscaled(p.x), SCALE.unscaled(p.y)]
}

fn distance(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn at(c: &Candidate) -> P {
    [c.position[0].into(), c.position[1].into()]
}

/// Start of each layer's first loop after the seam is placed.
fn placed_seams(placer: &Placer, object: &PrintObject) -> Vec<P> {
    object
        .layers
        .iter()
        .enumerate()
        .map(|(l, layer)| {
            let ExtrusionEntity::Loop(source) = &layer.regions[0].perimeters.entities[0] else { panic!("a loop") };
            let mut copy = source.clone();
            placer.place(l, &mut copy, Point::default());
            first_point(&copy)
        })
        .collect()
}

fn points_of(seams: &[Seam]) -> impl Iterator<Item = &Candidate> {
    seams.iter().flat_map(|s| &s.points)
}

fn count(seam: &[Seam], paint: Paint) -> usize {
    points_of(seam).filter(|c| c.paint == paint).count()
}

fn only(seams: &[Seam]) -> &Seam {
    assert_eq!(seams.len(), 1);
    &seams[0]
}

#[test]
fn paint_proximity_beyond_painted_facet_heights_remains_a_soft_seam_preference() {
    let mut f = Fixture::new();
    let (lo, _) = bounds(f.part());
    paint(f.part(), |_, face| if on(face, 2, lo[2]) { ENFORCER } else { 0 });
    f.apply();
    f.prepare();
    f.first_loop(&SQUARE);
    let placer = f.placer();
    only(&placer.layers[0]);
    // The painted face is below the slice, but the paint radius still marks candidates.
    assert!(count(&placer.layers[0], Paint::Enforced) > 0);
}

#[test]
fn painted_seams_prefer_the_longer_candidate_patch_regardless_of_contour_origin() {
    for clockwise in [false, true] {
        for wrapped in [false, true] {
            let mut f = Fixture::with(true, 0.4);
            f.paint_sides(false);
            f.prepare();
            assert!(!f.object().model.volumes[0].kind.is_precise_seam_strong());
            f.first_loop(&[[9., 8.], [11., 8.], [10., 10.]]);
            let mut outline =
                f.points(&[[10., 20.], [7., 20.], [3.5, 10.], [0., 0.], [10., 0.], [20., 0.], [13., 20.]]);
            if clockwise {
                outline[1..].reverse();
            }
            if !wrapped {
                let neutral = f.points(&[[3.5, 10.]])[0];
                let start = outline.iter().position(|&p| p == neutral).unwrap();
                outline.rotate_left(start);
            }
            f.append(0, outline);
            let placer = f.placer();
            assert_eq!(placer.layers[0].len(), 2);
            let seam = &placer.layers[0][1];
            assert!(!seam.points.is_empty());
            assert_eq!(seam.points[0].paint == Paint::Enforced, wrapped, "{clockwise} {wrapped}");
            if wrapped {
                assert_eq!(seam.points.last().unwrap().paint, Paint::Enforced);
            }
            let extremes = f.points(&[[10., 0.], [10., 20.]]);
            let (bottom_y, top_y) = (xy(extremes[0])[1], xy(extremes[1])[1]);
            let (mut bottom_count, mut top_count, mut centers) = (0, 0, 0);
            for c in &seam.points {
                if c.paint == Paint::Enforced {
                    // With the small paint-radius fringe at the ends of each face.
                    let bottom = (at(c)[1] - bottom_y).abs() < 0.5;
                    let top = (at(c)[1] - top_y).abs() < 0.5;
                    assert!(bottom || top, "{:?}", c.position);
                    bottom_count += usize::from(bottom);
                    top_count += usize::from(top);
                }
                if c.central {
                    centers += 1;
                    assert_eq!(c.paint, Paint::Enforced);
                    assert!((at(c)[1] - bottom_y).abs() <= 0.5);
                }
            }
            assert!(top_count > 0);
            assert!(bottom_count > top_count);
            assert_eq!(centers, 1);
        }
    }
}

#[test]
fn full_surface_paint_preserves_unpainted_candidates_and_placed_seams() {
    for mode in ["back", "aligned", "random"] {
        for bevel in [false, true] {
            let mut expected: Vec<Vec<[f32; 3]>> = vec![];
            let mut expected_seams = vec![];
            for painted in [false, true] {
                let mut f = Fixture::with(false, 2.);
                set(&mut f.config, "seam_position", mode);
                if painted {
                    f.paint_sides(true);
                }
                f.apply();
                f.prepare();
                let outline: &[P] = if bevel {
                    &[[0., 1.], [1., 0.], [19., 0.], [20., 1.], [20., 19.], [19., 20.], [1., 20.], [0., 19.]]
                } else {
                    &SQUARE
                };
                f.same_loop(outline);
                let placer = f.placer();
                if !painted {
                    expected = placer.layers.iter().map(|l| points_of(l).map(|c| c.position).collect()).collect();
                    expected_seams = placed_seams(&placer, f.object());
                    continue;
                }
                assert_eq!(placer.layers.len(), expected.len());
                for (layer, want) in placer.layers.iter().zip(&expected) {
                    assert_eq!(points_of(layer).count(), want.len(), "{mode} {bevel}");
                    for (c, want) in points_of(layer).zip(want) {
                        assert_eq!(c.paint, Paint::Neutral);
                        assert!(!c.central);
                        let d: f32 = (0..3).map(|i| (c.position[i] - want[i]).powi(2)).sum();
                        assert!(d.sqrt() <= 1e-6, "{mode} {bevel}");
                    }
                }
                let actual = placed_seams(&placer, f.object());
                assert_eq!(actual.len(), expected_seams.len());
                for (a, b) in actual.iter().zip(&expected_seams) {
                    assert!(distance(*a, *b) <= 1e-6, "{mode} {bevel}: {a:?} {b:?}");
                }
            }
        }
    }
}

#[test]
fn full_surface_paint_preserves_strong_precise_seam_positions() {
    let mut expected = vec![];
    for painted in [false, true] {
        let mut f = Fixture::with(false, 2.);
        set(&mut f.config, "seam_position", "aligned");
        if painted {
            f.paint_sides(true);
        }
        let center = f.in_model([10., 0., 1.]);
        // Cross the front side without adding another printing surface.
        f.add_helper([4., 4., 4.], ModelVolumeType::PreciseSeamCenter).transform.set_offset(center);
        f.apply();
        f.prepare();
        f.same_loop(&SQUARE);
        let placer = f.placer();
        for layer in &placer.layers {
            let seam = only(layer);
            let precise = seam.points[seam.precise.expect("a Precise Seam point")].position;
            let d: f32 = (0..3).map(|i| (seam.position[i] - precise[i]).powi(2)).sum();
            assert!(d.sqrt() <= 1e-6);
        }
        let actual = placed_seams(&placer, f.object());
        if !painted {
            expected = actual;
            continue;
        }
        assert_eq!(actual.len(), expected.len());
        for (a, b) in actual.iter().zip(&expected) {
            assert!(distance(*a, *b) <= 1e-6);
        }
    }
}

#[test]
fn complete_side_wall_paint_is_neutral_away_from_unpainted_caps() {
    let mut f = Fixture::with(false, 2.);
    paint(f.part(), |_, [a, b, c]| {
        let z = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if z.abs() < 1e-6 { ENFORCER } else { 0 }
    });
    f.apply();
    f.prepare();
    f.same_loop(&SQUARE);
    let placer = f.placer();
    assert_eq!(placer.layers.len(), 10);
    assert!(points_of(&placer.layers[4]).all(|c| c.paint == Paint::Neutral));
    // Near a gray cap the old paint semantics stay.
    assert!(count(&placer.layers[0], Paint::Enforced) > 0);
}

#[test]
fn a_nearby_gray_or_blocked_facet_prevents_full_green_normalization() {
    for other in [0, BLOCKER] {
        let mut f = Fixture::with(false, 2.);
        let (lo, _) = bounds(f.part());
        let mesh = &f.model.objects[0].volumes[0].mesh;
        let first = mesh.indices().iter().position(|face| on(face.map(|i| mesh.vertices()[i]), 1, lo[1])).unwrap();
        paint(f.part(), |i, _| if i == first { other } else { ENFORCER });
        f.apply();
        f.prepare();
        f.first_loop(&SQUARE);
        let placer = f.placer();
        assert!(count(&placer.layers[0], Paint::Enforced) > 0);
        if other == BLOCKER {
            assert!(count(&placer.layers[0], Paint::Blocked) > 0);
        }
    }
}

#[test]
fn painted_seams_run_smoothly_along_a_smooth_contour() {
    let mut f = Fixture::with(false, 2.);
    f.paint_sides(false);
    f.prepare();
    assert_eq!(f.object().layers.len(), 10);
    // A circle touching the painted front face only near its lowest point; its vertices rotate by an
    // irregular fraction of a step on every layer.
    let center = [10., 6.2];
    let radius = 6.;
    let step = 2. * PI / 120.;
    let phases = [0.0, 0.62, 0.21, 0.87, 0.40, 0.05, 0.73, 0.31, 0.94, 0.18];
    f.loops_on_every_layer(|f, layer| {
        let points: Vec<P> = (0..120)
            .map(|i| {
                let angle = phases[layer] * step + step * f64::from(i);
                [center[0] + radius * angle.cos(), center[1] + radius * angle.sin()]
            })
            .collect();
        f.points(&points)
    });
    let placer = f.placer();
    let placed_center = xy(f.points(&[center])[0]);
    let along: Vec<f64> = placed_seams(&placer, f.object())
        .iter()
        .map(|s| {
            let angle = (s[1] - placed_center[1]).atan2(s[0] - placed_center[0]);
            assert!((angle + PI / 2.).abs() <= 0.3, "{angle} {s:?}");
            radius * angle
        })
        .collect();
    // SeamPlacer::enforcer_oversampling_distance.
    let spacing = 0.2;
    for w in along.windows(2) {
        assert!((w[1] - w[0]).abs() <= 0.25 * spacing, "{along:?}");
    }
    for w in along.windows(3) {
        assert!((w[2] - 2. * w[1] + w[0]).abs() <= 0.15 * spacing, "{along:?}");
    }
}

#[test]
fn seam_strings_leave_out_no_layer_below_their_start() {
    // Painting the top face enforces the top two layers, so the string starts at layer 39; layer 40 is out
    // of its reach, and the string turns down from there.
    let mut f = Fixture::with(false, 8.2);
    let (_, hi) = bounds(f.part());
    paint(f.part(), |_, face| if on(face, 2, hi[2]) { ENFORCER } else { 0 });
    f.apply();
    f.prepare();
    assert_eq!(f.object().layers.len(), 41);
    f.loops_on_every_layer(|f, layer| {
        if layer == 40 { f.points(&[[9., 9.], [11., 9.], [11., 11.], [9., 11.]]) } else { f.points(&SQUARE) }
    });
    let placer = f.placer();
    // Layer 0 is left out: with no layer below, it does not join the string.
    for i in 1..=39 {
        assert!(only(&placer.layers[i]).finalized, "layer {i}");
    }
}

#[test]
fn painted_seams_stay_at_a_corner_of_the_painted_side() {
    for mode in ["back", "aligned"] {
        let mut f = Fixture::with(false, 2.);
        set(&mut f.config, "seam_position", mode);
        f.paint_sides(false);
        f.prepare();
        f.same_loop(&SQUARE);
        let placer = f.placer();
        let corners = f.points(&SQUARE);
        for seam in placed_seams(&placer, f.object()) {
            let nearest = corners.iter().map(|&c| distance(xy(c), seam)).fold(f64::MAX, f64::min);
            assert!(nearest <= 0.45, "{mode} {seam:?}");
        }
    }
}

fn enforced_x(seam: &Seam) -> (f64, f64) {
    seam.points
        .iter()
        .filter(|c| c.paint == Paint::Enforced)
        .fold((f64::MAX, f64::MIN), |(lo, hi), c| (lo.min(at(c)[0]), hi.max(at(c)[0])))
}

#[test]
fn painted_ranges_end_exactly_where_the_paint_contour_crosses_the_layer() {
    let mut f = Fixture::new();
    f.paint_front(ENFORCER);
    f.prepare();
    f.first_loop(&[[-5., 0.2], [-0.3, 0.2], [25., 0.2], [25., 10.], [-5., 10.]]);
    let placer = f.placer();
    let seam = only(&placer.layers[0]);
    assert!(seam.exact_green);
    let face = f.points(&[[0., 0.2], [20., 0.2], [10., 0.2]]);
    let mut centers = 0;
    for c in seam.points.iter().filter(|c| c.paint == Paint::Enforced && c.central) {
        centers += 1;
        assert!(distance(at(c), xy(face[2])) < 1e-3);
    }
    let (first, last) = enforced_x(seam);
    assert!((first - xy(face[0])[0]).abs() <= 1e-3, "{first}");
    assert!((last - xy(face[1])[0]).abs() <= 1e-3, "{last}");
    assert_eq!(centers, 1);
}

#[test]
fn exact_paint_ends_do_not_depend_on_where_the_loop_starts() {
    for origin in 0..4 {
        let mut f = Fixture::new();
        f.paint_front(ENFORCER);
        f.prepare();
        f.clear_first_layer();
        let mut outline = f.points(&[[19.8, 0.2], [19.8, 19.8], [0.2, 19.8], [0.2, 0.2]]);
        outline.rotate_left(origin);
        f.append(0, outline);
        let placer = f.placer();
        let seam = only(&placer.layers[0]);
        assert!(seam.exact_green);
        let corners = f.points(&[[0.2, 0.2], [19.8, 0.2]]);
        for c in seam.points.iter().filter(|c| c.paint == Paint::Enforced) {
            assert!((at(c)[1] - xy(corners[0])[1]).abs() <= 1e-3, "origin {origin}");
        }
        let (first, last) = enforced_x(seam);
        assert!((first - xy(corners[0])[0]).abs() <= 1e-3, "origin {origin}: {first}");
        assert!((last - xy(corners[1])[0]).abs() <= 1e-3, "origin {origin}: {last}");
    }
}

#[test]
fn random_seams_stay_inside_exact_green_ranges_and_keep_varying() {
    for origin in 0..3 {
        for partial_blocker in [false, true] {
            let mut f = Fixture::with(false, 20.);
            set(&mut f.config, "seam_position", "random");
            f.paint_front(ENFORCER);
            if partial_blocker {
                // Blocks x = 8..12 on the green face throughout the height.
                let center = f.in_model([10., 0., 10.]);
                f.add_helper([4., 4., 22.], ModelVolumeType::PreciseSeamBlocked).transform.set_offset(center);
                f.apply();
            }
            f.prepare();
            assert_eq!(f.object().layers.len(), 100);
            f.loops_on_every_layer(|f, _| {
                let mut outline = f.points(&[[-5., 0.2], [10., 0.2], [25., 0.2], [25., 10.], [-5., 10.]]);
                outline.rotate_left(origin);
                outline
            });
            let placer = f.placer();
            for layer in &placer.layers {
                let seam = only(layer);
                assert!(seam.exact_green);
                if origin == 2 && partial_blocker {
                    assert_eq!(seam.points.last().unwrap().paint, Paint::Enforced);
                    assert_eq!(seam.points[0].paint, Paint::Neutral);
                }
                if partial_blocker {
                    assert!(count(layer, Paint::Blocked) > 0);
                }
            }
            let marks = f.points(&[[0., 0.2], [20., 0.2], [8., 0.2], [12., 0.2]]);
            let (first, last) = (xy(marks[0]), xy(marks[1]));
            let (begin, end) = (xy(marks[2])[0], xy(marks[3])[0]);
            let (mut min_x, mut max_x) = (f64::MAX, f64::MIN);
            for seam in placed_seams(&placer, f.object()) {
                let what = format!("{origin} {partial_blocker} {seam:?}");
                assert!((seam[1] - first[1]).abs() <= 1e-3, "{what}");
                assert!(seam[0] >= first[0] - 1e-3, "{what}");
                assert!(seam[0] <= last[0] + 1e-3, "{what}");
                if partial_blocker {
                    assert!(!(seam[0] > begin + 1e-3 && seam[0] < end - 1e-3), "{what}");
                }
                min_x = min_x.min(seam[0]);
                max_x = max_x.max(seam[0]);
            }
            assert!(max_x - min_x > 1.);
        }
    }
}

#[test]
fn projected_paint_boundaries_do_not_color_a_distant_contour_detour() {
    for state in [ENFORCER, BLOCKER] {
        let mut f = Fixture::new();
        f.paint_front(state);
        f.prepare();
        f.first_loop(&[[-5., 0.2], [5., 0.2], [5., 10.], [15., 10.], [15., 0.2], [25., 0.2], [25., 15.], [-5., 15.]]);
        let placer = f.placer();
        let seam = only(&placer.layers[0]);
        assert!(if state == ENFORCER { seam.exact_green } else { seam.exact_red });
        for point in f.points(&[[5., 10.], [15., 10.]]) {
            let c = seam.points.iter().find(|c| distance(at(c), xy(point)) < 1e-3).unwrap();
            assert_eq!(c.paint, Paint::Neutral);
        }
        let expected = if state == ENFORCER { Paint::Enforced } else { Paint::Blocked };
        assert!(count(&placer.layers[0], expected) > 0);
    }
}

#[test]
fn aligned_painted_seams_follow_the_middle_of_the_painted_band() {
    let mut f = Fixture::with(false, 2.);
    set(&mut f.config, "seam_position", "aligned");
    f.paint_front(ENFORCER);
    f.prepare();
    assert_eq!(f.object().layers.len(), 10);
    f.loops_on_every_layer(|f, layer| {
        let before = -0.05 - 0.04 * layer as f64;
        f.points(&[[-5., 0.2], [before, 0.2], [25., 0.2], [25., 10.], [-5., 10.]])
    });
    let placer = f.placer();
    let middle = xy(f.points(&[[10., 0.2]])[0]);
    for seam in placed_seams(&placer, f.object()) {
        assert!(distance(seam, middle) < 1e-3, "{seam:?}");
    }
}

const RED_OUTLINE: [P; 7] = [[-5., 0.2], [-0.1, 0.2], [10., 0.2], [20.1, 0.2], [25., 0.2], [25., 10.], [-5., 10.]];

#[test]
fn red_paint_blocks_its_exact_range_without_blocking_the_nearby_gray_contour() {
    for reverse in [false, true] {
        for wrap in [false, true] {
            let mut f = Fixture::new();
            f.paint_front(BLOCKER);
            f.prepare();
            let mut outline = f.points(&RED_OUTLINE);
            if wrap {
                outline.rotate_left(2);
            }
            if reverse {
                outline.reverse();
            }
            f.clear_first_layer();
            f.append(0, outline);
            let placer = f.placer();
            let seam = only(&placer.layers[0]);
            assert!(seam.exact_red);
            let front = f.points(&[[0., 0.2], [20., 0.2], [-0.1, 0.2], [20.1, 0.2]]);
            let (lower, upper) = (xy(front[0])[0], xy(front[1])[0]);
            let perimeter = Perimeter {
                points: &seam.points,
                width: seam.width,
                exact_enforced_ends: seam.exact_green,
                exact_blocked_ends: seam.exact_red,
            };
            let mut gray_near_edge = [false; 2];
            let (mut min, mut max) = (f64::MAX, f64::MIN);
            for (i, c) in seam.points.iter().enumerate() {
                let x = at(c)[0];
                if c.paint == Paint::Blocked {
                    min = min.min(x);
                    max = max.max(x);
                    assert!(x >= lower - 1e-3 && x <= upper + 1e-3, "{reverse} {wrap}: {x}");
                }
                for index in [2, 3] {
                    if distance(at(c), xy(front[index])) < 1e-4 {
                        gray_near_edge[index - 2] = true;
                        assert_eq!(c.paint, Paint::Neutral, "{reverse} {wrap}");
                        let target = [(0.5 * (lower + upper)) as f32, c.position[1]];
                        let projected = f64::from(perimeter.place_on_loop(i, target)[0]);
                        let edge = if projected < lower { lower - projected } else { projected - upper };
                        assert!(edge > 0.0 && edge < 3e-3, "{reverse} {wrap}: {edge}");
                    }
                }
            }
            assert!(gray_near_edge[0] && gray_near_edge[1]);
            assert!((min - lower).abs() <= 1e-3);
            assert!((max - upper).abs() <= 1e-3);
        }
    }
}

#[test]
fn seams_in_every_mode_stay_outside_the_exact_red_range() {
    for mode in ["aligned", "aligned_back", "back", "nearest", "random"] {
        let mut f = Fixture::with(false, 2.);
        set(&mut f.config, "seam_position", mode);
        f.paint_front(BLOCKER);
        f.prepare();
        f.same_loop(&RED_OUTLINE);
        let placer = f.placer();
        let front = f.points(&[[0., 0.2], [20., 0.2]]);
        let (lower, upper, y) = (xy(front[0])[0], xy(front[1])[0], xy(front[0])[1]);
        for layer in &placer.layers {
            assert_ne!(layer[0].points[layer[0].index].paint, Paint::Blocked, "{mode}");
        }
        for seam in placed_seams(&placer, f.object()) {
            assert!(!(seam[0] >= lower && seam[0] <= upper && (seam[1] - y).abs() < 1e-3), "{mode} {seam:?}");
        }
    }
}

#[test]
fn entire_red_surface_retains_the_existing_all_blocked_seam_fallback() {
    let mut f = Fixture::new();
    paint(f.part(), |_, _| BLOCKER);
    f.apply();
    f.prepare();
    f.same_loop(&[[0.2, 0.2], [19.8, 0.2], [19.8, 19.8], [0.2, 19.8]]);
    let placer = f.placer();
    assert!(!placer.layers[0][0].exact_red);
    assert!(points_of(&placer.layers[0]).all(|c| c.paint == Paint::Blocked));
    assert!(placed_seams(&placer, f.object())[0].iter().all(|v| v.is_finite()));
}

/// Candidates of one loop through `points` at z = 0: neutral with angle 0 unless given.
fn candidates(points: &[P], paint: &[Paint], angles: &[f32]) -> Vec<Candidate> {
    points
        .iter()
        .enumerate()
        .map(|(i, &[x, y])| Candidate {
            position: [x as f32, y as f32, 0.],
            angle: angles.get(i).copied().unwrap_or(0.),
            visibility: 0.,
            overhang: 0.,
            embedded: 0.,
            paint: paint.get(i).copied().unwrap_or(Paint::Neutral),
            central: false,
        })
        .collect()
}

fn loop_of(points: &[Candidate]) -> Perimeter<'_> {
    Perimeter { points, width: 0., exact_enforced_ends: false, exact_blocked_ends: false }
}

fn placed(perimeter: &Perimeter<'_>, index: usize, target: P) -> P {
    let [x, y, _] = perimeter.place_on_loop(index, target.map(|v| v as f32));
    [x.into(), y.into()]
}

#[test]
fn seams_placed_on_a_regular_polygon_with_an_even_vertex_count_lie_on_the_ray_from_its_center() {
    let center = [3., -2.];
    let radius = 5.;
    let step = 2. * PI / 24.;
    let points: Vec<P> = (0..24)
        .map(|i| {
            let angle = (0.3 + f64::from(i)) * step;
            [center[0] + radius * angle.cos(), center[1] + radius * angle.sin()]
        })
        .collect();
    let points = candidates(&points, &[], &[]);
    let perimeter = loop_of(&points);
    for offset in [-0.1, -0.03, 0.0, 0.05, 0.12] {
        for d in [3.5, 5.0, 6.5] {
            let angle: f64 = 5.3 * step + offset;
            let target = [center[0] + d * angle.cos(), center[1] + d * angle.sin()];
            let from_5 = placed(&perimeter, 5, target);
            let from_6 = placed(&perimeter, 6, target);
            assert!(((from_5[1] - center[1]).atan2(from_5[0] - center[0]) - angle).abs() <= 1e-5);
            assert!(distance(from_5, center) <= radius + 1e-5);
            assert!(distance(from_5, center) >= radius * (step / 2.).cos() - 1e-5);
            assert!(distance(from_6, from_5) < 1e-5);
        }
    }
}

#[test]
fn seams_placed_on_the_loop_do_not_depend_on_the_chosen_candidate() {
    let points =
        candidates(&[[-1., 0.], [0., 0.], [0.2, 0.], [1., 0.], [1., 5.], [-6., 5.]], &[Paint::Enforced; 6], &[]);
    let perimeter = loop_of(&points);
    for target in [[0., 3.], [0., 0.5], [0.5, 1.]] {
        let from_1 = placed(&perimeter, 1, target);
        let from_2 = placed(&perimeter, 2, target);
        assert!(distance(from_2, from_1) < 1e-5, "{target:?} {from_1:?} {from_2:?}");
    }
    assert!(distance(placed(&perimeter, 2, [0., 0.5]), [0., 0.]) < 1e-5);
}

const SHORT: [P; 5] = [[-1., 0.], [0., 0.], [1., 0.], [1., 2.], [-1., 2.]];

#[test]
fn seams_placed_on_a_short_loop_follow_a_moving_target_continuously() {
    let points = candidates(&SHORT, &[Paint::Enforced; 5], &[]);
    let perimeter = loop_of(&points);
    let mut previous = placed(&perimeter, 1, [1., 0.]);
    for i in 1..=500 {
        let target = [1., 0.01 * f64::from(i)];
        let seam = placed(&perimeter, 1, target);
        if target[1] <= 2. {
            assert!(distance(seam, target) < 1e-5, "{target:?} {seam:?}");
        }
        assert!(distance(seam, previous) <= 0.0101, "{target:?} {seam:?}");
        previous = seam;
    }
    assert!(distance(previous, [0.25, 2.]) < 1e-5, "{previous:?}");
}

#[test]
fn seams_placed_on_the_loop_stay_in_the_allowed_arc() {
    let points: Vec<P> = (0..60)
        .map(|i| {
            let angle = 2. * PI * f64::from(i) / 60.;
            [10. * angle.cos(), 10. * angle.sin()]
        })
        .collect();
    let target = points[16];
    let run_end = points[13];
    let toward = distance(points[14], run_end);
    let past_end: P = std::array::from_fn(|k| run_end[k] + 0.2 * (points[14][k] - run_end[k]) / toward);
    let placed_with = |types: &[Paint], exact: bool| {
        let c = candidates(&points, types, &[]);
        let perimeter = Perimeter { exact_enforced_ends: exact, ..loop_of(&c) };
        placed(&perimeter, 12, target)
    };
    let close = |a: P, b: P| assert!(distance(a, b) < 1e-5, "{a:?} {b:?}");
    let mut types = [Paint::Neutral; 60];
    // Enforced run 10..13: the seam may go 0.2 mm past its end, but not into a Blocked candidate.
    types[10..14].fill(Paint::Enforced);
    close(placed_with(&types, false), past_end);
    close(placed_with(&types, true), run_end);
    types[14] = Paint::Blocked;
    close(placed_with(&types, false), run_end);
    // A candidate that is not Enforced stays between the Blocked candidates around it.
    types[10..14].fill(Paint::Neutral);
    types[40] = Paint::Blocked;
    close(placed_with(&types, false), run_end);
    types[40] = Paint::Neutral;
    close(placed_with(&types, false), target);
    types[14] = Paint::Neutral;
    close(placed_with(&types, false), target);
}

#[test]
fn seams_placed_on_a_short_loop_keep_to_the_closest_solution_as_the_target_moves() {
    let points = candidates(&SHORT, &[Paint::Enforced; 5], &[]);
    let perimeter = loop_of(&points);
    let mut previous = placed(&perimeter, 1, [-0.1, 1.]);
    for i in 1..=1000 {
        let target = [-0.1, 1. + 0.0001 * f64::from(i)];
        let seam = placed(&perimeter, 1, target);
        assert!((seam[0] + 1.).abs() < 1e-5, "{target:?} {seam:?}");
        assert!(distance(seam, previous) <= 0.0011);
        previous = seam;
    }
}

#[test]
fn seams_placed_on_the_loop_respect_a_painted_run_ending_on_the_closing_edge() {
    let base: [P; 6] = [[0., 0.], [10., 0.], [10., 10.], [-10., 10.], [-10., 0.1], [-10., 0.]];
    let mut base_types = [Paint::Enforced; 6];
    base_types[5] = Paint::Neutral;
    // C++ also offsets the loop behind another one; here each wall has its own list.
    for rotation in [0, 3] {
        let mut points = base;
        let mut types = base_types;
        points.rotate_left(rotation);
        types.rotate_left(rotation);
        let points = candidates(&points, &types, &[]);
        let seam = placed(&loop_of(&points), (6 - rotation) % 6, [-5., 0.]);
        assert!(distance(seam, [-0.2, 0.]) < 1e-5, "{rotation}: {seam:?}");
    }
}

#[test]
fn seams_held_at_the_allowed_arc_keep_their_end_across_the_arc_midpoint() {
    let mut types = [Paint::Neutral; 5];
    types[0] = Paint::Enforced;
    let points = candidates(&[[0., 0.], [10., 0.], [10., 1.], [-1., 1.], [-1., 0.]], &types, &[]);
    for i in 0..=200 {
        let target = [8.9 + 0.001 * f64::from(i), 1.];
        let seam = placed(&loop_of(&points), 0, target);
        assert!(distance(seam, [0.2, 0.]) < 1e-5, "{target:?} {seam:?}");
    }
}

#[test]
fn seams_placed_on_the_loop_stay_at_the_arc_end_their_solution_leaves_through() {
    let mut types = [Paint::Enforced; 6];
    types[1] = Paint::Neutral;
    let points = candidates(&[[0., 0.], [3., 0.], [4.2, 0.], [100., 0.], [100., 100.], [0., 100.]], &types, &[]);
    let a = 1. / 2f64.sqrt();
    for i in 0..=200 {
        let x = 0.1 + 0.001 * f64::from(i);
        let normal = [a * (1. - x / 3.), a + (1. - a) * x / 3.];
        let target = [x + 2.15 * normal[0] / normal[1], 2.15];
        let seam = placed(&loop_of(&points), 2, target);
        assert!(distance(seam, [x.min(0.2), 0.]) < 1e-4, "{x}: {seam:?}");
    }
}

#[test]
fn seams_placed_on_the_loop_do_not_jump_at_duplicated_points() {
    let points = candidates(&[[0., 0.], [9., 0.], [10., 0.], [10., 0.], [10., 10.], [0., 10.]], &[], &[]);
    let perimeter = loop_of(&points);
    let mut previous = placed(&perimeter, 1, [10.1, 0.]);
    for i in 1..=200 {
        let target = [10.1, -0.001 * f64::from(i)];
        let seam = placed(&perimeter, 1, target);
        assert!(distance(seam, previous) <= 0.0011, "{target:?} {seam:?}");
        assert!(distance(seam, [10., 0.]) <= 0.11);
        previous = seam;
    }
}

#[test]
fn corner_influence_is_full_near_a_corner_and_fades_out_along_the_loop() {
    let mut points: Vec<P> = (0..=30).map(|i| [0.1 * f64::from(i), 0.]).collect();
    points.extend([[3., 3.], [0., 3.]]);
    let influence = |degrees: f32, index: usize, expected: f32| {
        let mut angles = vec![0.; points.len()];
        angles[10] = degrees * std::f32::consts::PI / 180.;
        let c = candidates(&points, &[], &angles);
        let actual = loop_of(&c).corner_influence(index, 0.4, 0.8);
        assert!((actual - expected).abs() <= 1e-4, "{degrees} {index}: {actual}");
    };
    influence(45., 10, 1.);
    influence(-45., 14, 1.);
    influence(45., 6, 1.);
    influence(45., 16, 0.5);
    influence(45., 18, 0.);
    influence(45., 25, 0.);
    influence(22.5, 10, 0.5);
    influence(10., 10, 0.);
}

#[test]
fn seam_painting_acts_only_from_model_parts_and_negative_volumes() {
    use ModelVolumeType::*;
    for kind in [ModelPart, NegativeVolume, ParameterModifier, SupportBlocker, SupportEnforcer] {
        let mut f = Fixture::new();
        // A 2 mm strip along the front side, painted while it is a part.
        let helper = f.add_helper([20., 2., 0.4], ModelPart);
        paint(helper, |_, _| ENFORCER);
        let painted = helper.seam_facets.clone();
        let id = helper.id;
        assert!(painted != FacetsAnnotation::default());
        let count_enforced = |f: &mut Fixture| {
            f.apply();
            f.prepare();
            f.first_loop(&SQUARE);
            let placer = f.placer();
            only(&placer.layers[0]);
            // The volume in the print's model keeps its painting whatever its type.
            let volume = f.object().model.volumes.iter().find(|v| v.id == id).unwrap();
            assert!(volume.seam_facets == painted);
            count(&placer.layers[0], Paint::Enforced)
        };
        f.model.objects[0].volumes[1].kind = kind;
        let acts = matches!(kind, ModelPart | NegativeVolume);
        assert_eq!(count_enforced(&mut f) > 0, acts, "{kind:?}");
        if !acts {
            f.model.objects[0].volumes[1].kind = ModelPart;
            assert!(count_enforced(&mut f) > 0, "{kind:?}");
        }
    }
}

#[test]
fn precise_seam_removes_path_junction_duplicates_but_preserves_separate_visits() {
    for enabled in [false, true] {
        for self_touch in [false, true] {
            let mut f = Fixture::new();
            if enabled {
                // Turns normalization on without touching the loop.
                f.add_helper([1., 1., 1.], ModelVolumeType::PreciseSeamNeutral).transform.set_offset([100., 100., 0.]);
                f.apply();
            }
            f.prepare();
            f.clear_first_layer();
            let vertices: &[P] = if self_touch {
                &[[2., 2.], [10., 2.], [18., 10.], [10., 2.], [2., 18.]]
            } else {
                &[[2., 2.], [18., 2.], [18., 18.], [2., 18.]]
            };
            let outline = f.points(vertices);
            let entity = ExtrusionEntity::Loop(make_loop(outline.clone(), EXTERNAL, -1, true));
            f.region(0).perimeters.entities.push(entity);
            let placer = f.placer();
            let warning = orca_seams::precise::warning(&f.print, std::slice::from_ref(&placer));
            if enabled {
                assert!(warning.contains("had no effect on the seam"), "{warning}");
                assert!(warning.contains("\"object.stl\""), "{warning}");
            } else {
                assert!(warning.is_empty(), "{warning}");
            }
            let seam = only(&placer.layers[0]);
            let copies = if enabled { 1 } else { 2 };
            assert_eq!(seam.points.len(), copies * outline.len(), "{enabled} {self_touch}");
            for &p in &outline {
                let target = [SCALE.unscaled(p.x) as f32, SCALE.unscaled(p.y) as f32];
                let input = outline.iter().filter(|&&q| q == p).count();
                let actual = seam.points.iter().filter(|c| [c.position[0], c.position[1]] == target).count();
                assert_eq!(actual, copies * input);
            }
            if enabled {
                for (i, c) in seam.points.iter().enumerate() {
                    assert!(c.angle.is_finite());
                    assert_ne!(c.position, seam.points[(i + 1) % seam.points.len()].position);
                }
            }
        }
    }
}

fn check_applied(f: &Fixture, expected: &Model) {
    assert_eq!(f.print.objects.len(), 1);
    let (actual, wanted) = (&f.object().model.volumes, &expected.objects[0].volumes);
    assert_eq!(actual.len(), wanted.len());
    for (a, w) in actual.iter().zip(wanted) {
        assert!(a.id == w.id);
        assert_eq!(a.kind, w.kind);
        for (x, y) in a.transform.matrix.iter().flatten().zip(w.transform.matrix.iter().flatten()) {
            assert!((x - y).abs() <= 1e-9);
        }
    }
}

#[test]
fn print_apply_synchronizes_support_and_seam_helpers_through_type_changes_and_restored_models() {
    for changed in 0..3 {
        let mut f = Fixture::new();
        f.add_helper([1., 1., 1.], ModelVolumeType::SupportBlocker);
        f.add_helper([1., 1., 1.], ModelVolumeType::PreciseSeamCenter);
        f.apply();
        f.prepare();
        let before = f.model.clone();
        let volumes = &mut f.model.objects[0].volumes;
        if changed == 0 || changed == 2 {
            volumes[1].kind =
                if changed == 2 { ModelVolumeType::PreciseSeamLeft } else { ModelVolumeType::SupportEnforcer };
            volumes[1].transform.set_offset([3., 4., 0.]);
        }
        if changed == 1 || changed == 2 {
            volumes[2].kind =
                if changed == 2 { ModelVolumeType::SupportBlocker } else { ModelVolumeType::PreciseSeamRight };
            volumes[2].transform.set_offset([-3., 2., 0.]);
        }
        if changed == 2 {
            volumes.swap(1, 2);
        }
        let after = f.model.clone();
        for model in [&after, &before, &after] {
            f.model = model.clone();
            f.apply();
            check_applied(&f, model);
        }
    }
}

/// The rectangle between two corners in layer coordinates.
fn rectangle(f: &Fixture, a: P, b: P) -> [P; 2] {
    let p = f.points(&[a, b]);
    let (a, b) = (xy(p[0]), xy(p[1]));
    [[a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]]
}

fn near_boundary(p: P, [min, max]: [P; 2], tolerance: f64) -> bool {
    let near: [bool; 2] = std::array::from_fn(|k| (p[k] - min[k]).abs().min((p[k] - max[k]).abs()) < tolerance);
    let inside: [bool; 2] = std::array::from_fn(|k| p[k] > min[k] - tolerance && p[k] < max[k] + tolerance);
    (near[0] && inside[1]) || (near[1] && inside[0])
}

/// How many walls take their candidates from each rectangle; no wall may mix two of them.
fn walls_per_rectangle(seams: &[Seam], rectangles: &[[P; 2]]) -> Vec<usize> {
    let mut result = vec![0; rectangles.len()];
    for seam in seams {
        let mut hits = vec![false; rectangles.len()];
        for c in &seam.points {
            let mut matched = 0;
            for (hit, &r) in hits.iter_mut().zip(rectangles) {
                if near_boundary(at(c), r, 0.5) {
                    *hit = true;
                    matched += 1;
                }
            }
            assert_eq!(matched, 1, "{:?}", c.position);
        }
        assert!(hits.iter().filter(|&&h| h).count() <= 1);
        for (total, hit) in result.iter_mut().zip(hits) {
            *total += usize::from(hit);
        }
    }
    result
}

fn square(a: f64, b: f64, size: f64) -> [P; 4] {
    [[a, b], [a + size, b], [a + size, b + size], [a, b + size]]
}

fn island(loops: Vec<ExtrusionLoop>) -> ExtrusionEntity {
    ExtrusionEntity::Collection(ExtrusionEntityCollection {
        entities: loops.into_iter().map(ExtrusionEntity::Loop).collect(),
        ..Default::default()
    })
}

/// A fixture whose first layer holds these islands, each a list of (outline, role, inset).
fn islands(islands: &[&[([P; 4], ExtrusionRole, i32)]]) -> Fixture {
    let mut f = Fixture::new();
    f.prepare();
    f.clear_first_layer();
    for loops in islands {
        let loops = loops.iter().map(|&(o, role, inset)| make_loop(f.points(&o), role, inset, false)).collect();
        let entity = island(loops);
        f.region(0).perimeters.entities.push(entity);
    }
    f
}

#[test]
fn fully_overhanging_outer_loop_is_its_own_seam_perimeter_regardless_of_island_order() {
    for overhang_first in [false, true] {
        let a: &[_] = &[(square(2., 2., 6.), EXTERNAL, 0)];
        let b: &[_] = &[(square(12., 2., 6.), OVERHANG, 0), (square(13.5, 3.5, 3.), OVERHANG, 1)];
        let f = islands(&if overhang_first { [b, a] } else { [a, b] });
        let placer = f.placer();
        assert_eq!(placer.layers[0].len(), 2);
        let rectangles = [rectangle(&f, [2., 2.], [8., 8.]), rectangle(&f, [12., 2.], [18., 8.])];
        assert_eq!(walls_per_rectangle(&placer.layers[0], &rectangles), [1, 1]);
    }
}

#[test]
fn external_role_selects_the_outer_loop_when_inset_idx_is_unknown() {
    let f = islands(&[&[(square(2., 2., 6.), EXTERNAL, -1), (square(3.5, 3.5, 3.), INNER, -1)]]);
    let placer = f.placer();
    only(&placer.layers[0]);
    assert_eq!(walls_per_rectangle(&placer.layers[0], &[rectangle(&f, [2., 2.], [8., 8.])]), [1]);
}

#[test]
fn a_collection_without_a_recognizable_outer_loop_gets_its_own_fallback_polygon() {
    let f = islands(&[&[(square(2., 2., 6.), EXTERNAL, 0)], &[(square(12., 2., 6.), OVERHANG, -1)]]);
    let placer = f.placer();
    assert_eq!(placer.layers[0].len(), 2);
    let rectangles = [rectangle(&f, [2., 2.], [8., 8.]), rectangle(&f, [12., 2.], [18., 8.])];
    assert_eq!(walls_per_rectangle(&placer.layers[0], &rectangles), [1, 1]);
}

#[test]
fn mixed_overhang_and_external_outer_loop_is_taken_once() {
    for inset in [0, -1] {
        let mut f = Fixture::new();
        f.prepare();
        f.clear_first_layer();
        let mut mixed = make_loop(f.points(&square(2., 2., 6.)), EXTERNAL, inset, true);
        mixed.paths[0].role = OVERHANG;
        let inner = make_loop(f.points(&square(3.5, 3.5, 3.)), INNER, if inset == 0 { 1 } else { -1 }, false);
        f.region(0).perimeters.entities.push(island(vec![mixed, inner]));
        let placer = f.placer();
        only(&placer.layers[0]);
        assert_eq!(walls_per_rectangle(&placer.layers[0], &[rectangle(&f, [2., 2.], [8., 8.])]), [1]);
    }
}

#[test]
fn contour_boundary_type_is_independent_of_extrusion_direction() {
    for hole in [false, true] {
        for clockwise in [false, true] {
            let mut f = Fixture::new();
            f.prepare();
            f.clear_first_layer();
            let mut points = f.points(&INSET_SQUARE);
            if Polygon::new(points.clone()).is_counter_clockwise() == clockwise {
                points.reverse();
            }
            let mut l = make_loop(points, EXTERNAL, -1, false);
            l.loop_role = if hole { ExtrusionLoop::HOLE } else { 0 };
            f.region(0).perimeters.entities.push(ExtrusionEntity::Loop(l));
            let placer = f.placer();
            assert_eq!(only(&placer.layers[0]).hole == Some(true), hole, "{hole} {clockwise}");
        }
    }
}

fn contour(seam: &Seam, nozzle: f64) -> Contour {
    Contour {
        points: seam.points.iter().map(at).collect(),
        hole: seam.hole == Some(true),
        reliable: seam.hole.is_some(),
        width: seam.width.into(),
        nozzle,
    }
}

#[test]
fn seam_strings_retain_the_legacy_search_when_geometry_finds_no_continuation() {
    let mut f = Fixture::with(false, 2.);
    f.prepare();
    assert_eq!(f.object().layers.len(), 10);
    f.same_loop(&INSET_SQUARE);
    for i in 0..10 {
        // Alternating roles fail geometric admissibility while keeping the candidates.
        let ExtrusionEntity::Loop(l) = &mut f.region(i).perimeters.entities[0] else { panic!("a loop") };
        l.loop_role = if i % 2 == 0 { 0 } else { ExtrusionLoop::HOLE };
    }
    let placer = f.placer();
    for i in 1..10 {
        assert!(only(&placer.layers[i]).finalized, "layer {i}");
    }
    let geometry = (0..2).map(|i| vec![contour(&placer.layers[i][0], 0.4)]).collect();
    let result = Resolver::new(geometry, Default::default()).resolve(0, 0, placer.layers[0][0].index, 1, -1.);
    // Outcome::None.
    assert!(result.contours.is_empty(), "{result:?}");
}

#[test]
fn seam_strings_search_all_nondominated_contour_alternatives() {
    let mut f = Fixture::with(false, 2.);
    f.prepare();
    assert_eq!(f.object().layers.len(), 10);
    for i in 0..10 {
        for region in &mut f.print.objects[0].layers[i].regions {
            region.perimeters.entities.clear();
        }
        // On odd layers both continuations share the rear edge, but their bounds defeat unique matching.
        let outlines: &[[P; 4]] = if i % 2 == 0 {
            &[INSET_SQUARE]
        } else {
            &[[[2., 2.], [20., 2.], [18., 18.], [2., 18.]], [[2., 2.], [21., 2.], [18., 18.], [2., 18.]]]
        };
        for outline in outlines {
            let points = f.points(outline);
            f.append(i, points);
        }
    }
    let placer = f.placer();
    for i in 1..10 {
        assert!(placer.layers[i].iter().any(|s| s.finalized), "layer {i}");
    }
}

/// C++ cancels from the callback once a string is finalized; the port's callback sees no partial result, so
/// the test cancels at the last check of a full run, which alignment makes after its last string.
#[test]
fn seam_alignment_remains_cancellable_after_a_string_is_finalized() {
    let mut f = Fixture::with(false, 2.);
    f.prepare();
    f.same_loop(&INSET_SQUARE);
    let mut checks = 0;
    let placer = Placer::with_cancel(f.object(), &f.print.settings, &mut || {
        checks += 1;
        Ok(())
    })
    .unwrap();
    assert!(placer.layers.iter().flatten().any(|s| s.finalized));
    // Before alignment there is one check at the start, one per layer and two around the paint.
    let before_alignment = 1 + f.object().layers.len() + 2;
    assert!(checks > before_alignment, "{checks}");
    let mut left = checks;
    let canceled = Placer::with_cancel(f.object(), &f.print.settings, &mut || {
        left -= 1;
        if left == 0 { Err(Error::Slicing("canceled".into())) } else { Ok(()) }
    });
    assert!(canceled.is_err());
}

#[test]
fn seam_extraction_preserves_unknown_boundary_roles_for_open_extrusion_paths() {
    for open in [false, true] {
        let mut f = Fixture::new();
        f.prepare();
        f.clear_first_layer();
        let points = f.points(&[[2., 2.], [18., 2.], [18., 18.]]);
        if open {
            let mut path = make_loop(points, EXTERNAL, -1, false).paths.remove(0);
            path.polyline.points.pop();
            f.region(0).perimeters.entities.push(ExtrusionEntity::Path(path));
        } else {
            f.append(0, points);
        }
        let placer = f.placer();
        assert_eq!(only(&placer.layers[0]).hole.is_some(), !open);
    }
}

#[test]
fn staggered_inner_seam_stays_next_to_a_seam_on_a_hairpin_corner() {
    let mut f = Fixture::with(false, 0.2);
    set(&mut f.config, "staggered_inner_seams", "1");
    f.apply();
    f.prepare();
    f.clear_first_layer();
    // A hole with an 8 mm slit into the material, 1 nm wide at its opening.
    let tip = f.points(&[[10., 14.]])[0];
    let mut hole = f.points(&[[10., 6.], [6., 6.], [6., 4.], [14., 4.], [14., 6.]]);
    hole.push(Point::new(hole[0].x + 1, hole[0].y));
    hole.push(tip);
    hole.reverse();
    let mut hole_loop = make_loop(hole, EXTERNAL, 0, false);
    hole_loop.loop_role = ExtrusionLoop::HOLE;
    // The inner wall sits 0.4 mm into the material and runs around the slit.
    let outline = f.points(&[
        [9.6, 6.4],
        [5.6, 6.4],
        [5.6, 3.6],
        [14.4, 3.6],
        [14.4, 6.4],
        [10.4, 6.4],
        [10.4, 14.4],
        [9.6, 14.4],
    ]);
    let mut inner = make_loop(outline, INNER, 1, false);
    inner.paths[0].polyline.points.reverse();
    let outer = make_loop(f.points(&square(2., 2., 16.)), EXTERNAL, 0, false);
    f.region(0).perimeters.entities.push(island(vec![outer, hole_loop, inner.clone()]));
    let placer = f.placer();
    let tip_xy = xy(tip);
    let seam = placer.layers[0]
        .iter()
        .map(|s| s.points[s.index])
        .find(|c| distance(at(c), tip_xy) < 0.01)
        .expect("the planned seam of the hole is the slit tip");
    // The bound of the C++ test, not π itself.
    #[allow(clippy::approx_constant)]
    let near_reversal = -3.14159;
    assert!(seam.angle < near_reversal, "{}", seam.angle);
    // Short of a full reversal: cos(angle / 2) is positive.
    assert!(seam.angle > -std::f32::consts::PI);
    placer.place(0, &mut inner, Point::default());
    assert!(distance(first_point(&inner), tip_xy) <= 1.0, "{:?} {tip_xy:?}", first_point(&inner));
}
