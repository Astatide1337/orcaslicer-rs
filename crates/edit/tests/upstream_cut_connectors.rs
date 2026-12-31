//! Scenarios from the pinned tests/libslic3r/test_cut_connectors.cpp.

use orca_edit::{Cut, CutSide};
use orca_geometry::{BoundingBoxf3, Transformation, assemble_transform};
use orca_mesh::{IndexedTriangleSet, its_make_cube, its_make_cylinder};
use orca_model::{CutInfo, ModelObject, ModelVolumeType};

/// Mesh vertices are floats, so measurements through a rotated cut frame carry rounding.
const EPS: f64 = 1e-4;
const HOLE_OVERLAP: f64 = 0.05;
const PLUG: i32 = 0;
const DOWEL: i32 = 1;
const SNAP: i32 = 2;

/// A part measured in the cut plane's frame, along the normal and away from the cut face at Z = 0.
#[derive(Debug, Default)]
struct PartExtent {
    solid_face: f64,
    hole_depth: f64,
    hole_overlap: f64,
    peg_height: f64,
}

fn extent(mesh: &IndexedTriangleSet, t: Transformation) -> BoundingBoxf3 {
    let mut bounds = BoundingBoxf3::default();
    for &p in mesh.vertices() {
        bounds.merge(t.transform_point(p.map(f64::from)));
    }
    bounds
}

fn measure(part: &ModelObject, to_cut_frame: Transformation, upper: bool) -> PartExtent {
    let sign = if upper { 1. } else { -1. };
    let mut out = PartExtent { solid_face: f64::NAN, ..Default::default() };
    for volume in &part.volumes {
        let bb = extent(&volume.mesh, to_cut_frame.compose(volume.transform));
        let near = sign * if upper { bb.min[2] } else { bb.max[2] };
        let far = sign * if upper { bb.max[2] } else { bb.min[2] };
        if volume.cut_info.is_none() {
            out.solid_face = near;
        } else if volume.kind == ModelVolumeType::NegativeVolume {
            (out.hole_depth, out.hole_overlap) = (far, -near);
        } else {
            out.peg_height = -near;
        }
    }
    out
}

/// A 25 mm cube centred on the origin, so a plane through the origin cuts it in half.
fn centred_cube() -> ModelObject {
    let mut object = ModelObject::default();
    let mut cube = its_make_cube(25., 25., 25.);
    cube.translate([-12.5; 3]);
    object.add_volume(cube, ModelVolumeType::ModelPart);
    object.add_instance(Transformation::default());
    object
}

fn cut(plane: Transformation, create_dowels: bool) -> Cut {
    let side = CutSide { keep: true, flip: false, place: false };
    Cut {
        instance: 0,
        plane,
        upper: side,
        lower: side,
        as_parts: false,
        keep_paint: false,
        create_dowels,
        connector_start: Some(1),
    }
}

/// A plane through the cube's centre and a tilted, shifted one.
fn planes() -> [Transformation; 2] {
    let tilted = assemble_transform([1., 2., 3.], [0.4, 0.3, 0.], [1.; 3], [1.; 3]);
    [Transformation::default(), tilted]
}

/// Cuts the cube with one connector placed as the cut gizmo places it: a plug sits on the upper
/// side of the plane, a dowel is doubled and centred on it.
fn cut_with_connector(plane: Transformation, kind: i32, depth: f32, tolerance: f32) -> (PartExtent, PartExtent, f64) {
    let dowel = kind == DOWEL;
    let height = f64::from(if dowel { 2. * depth } else { depth });
    let rotation = Transformation::from_linear(plane.decompose().unwrap().rotation);
    let normal = rotation.transform_point([0., 0., 1.]);
    let lift = if dowel { 0. } else { 0.5 * height };
    let offset = plane.offset();
    let mut translation = Transformation::default();
    translation.set_offset(std::array::from_fn(|i| offset[i] + lift * normal[i]));

    let mut object = centred_cube();
    let connector =
        object.add_volume(its_make_cylinder(1., 1., 2. * std::f64::consts::PI / 360.), ModelVolumeType::NegativeVolume);
    let scale = Transformation::from_linear([[2., 0., 0.], [0., 2., 0.], [0., 0., height]]);
    connector.transform = translation.compose(rotation).compose(scale);
    connector.cut_info = Some(CutInfo { connector_type: kind, radius_tolerance: 0., height_tolerance: tolerance });

    let parts = cut(plane, dowel).perform_with_plane(&object, |_, _| true).unwrap();
    assert_eq!(parts.len(), if dowel { 3 } else { 2 });
    let to_cut_frame = plane.inverse();
    let pin = dowel.then(|| {
        let pin = &parts[2].volumes[0];
        extent(&pin.mesh, pin.transform).size()[2]
    });
    (measure(&parts[0], to_cut_frame, true), measure(&parts[1], to_cut_frame, false), pin.unwrap_or_default())
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= EPS, "{a} != {b}");
}

#[test]
fn a_plug_hole_is_depth_plus_tolerance_deep_and_the_peg_depth_high() {
    let depth = 3f32;
    for plane in planes() {
        for tolerance in [0f32, 0.1, 1.] {
            for kind in [PLUG, SNAP] {
                let (upper, lower, _) = cut_with_connector(plane, kind, depth, tolerance);
                near(upper.solid_face, 0.);
                near(upper.hole_depth, f64::from(depth + tolerance));
                // The hole must break through the cut face, or the boolean leaves a skin over it.
                near(upper.hole_overlap, HOLE_OVERLAP);
                near(lower.solid_face, 0.);
                near(lower.peg_height, f64::from(depth));
            }
        }
    }
}

#[test]
fn dowel_holes_each_get_half_the_tolerance() {
    let depth = 3f32;
    for plane in planes() {
        for tolerance in [0f32, 0.1, 1.] {
            let (upper, lower, pin) = cut_with_connector(plane, DOWEL, depth, tolerance);
            let hole = f64::from(depth) + 0.5 * f64::from(tolerance);
            for part in [upper, lower] {
                near(part.solid_face, 0.);
                near(part.hole_depth, hole);
                near(part.hole_overlap, HOLE_OVERLAP);
            }
            near(pin, 2. * f64::from(depth));
        }
    }
}

#[test]
fn a_cut_without_connectors_leaves_a_solid_on_each_side() {
    let parts = cut(Transformation::default(), false).perform_with_plane(&centred_cube(), |_, _| true).unwrap();
    assert_eq!(parts.len(), 2);
    near(measure(&parts[0], Transformation::default(), true).solid_face, 0.);
    near(measure(&parts[1], Transformation::default(), false).solid_face, 0.);
}
