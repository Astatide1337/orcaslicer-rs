//! What the original looks for once a plate is sliced: paths of different objects that meet, and paths beside the bed.
use crate::plate::Plate;
use crate::run::Export;
use orca_config::enums::{WipeTowerType, WipeTowerWallType};
use orca_config::option::get_at;
use orca_config::static_config::PrintConfig;
use orca_gcode::conflict::{Bucket, Layer, check};
use orca_gcode::{
    kinematics::MachineFrameTransform,
    processor::{MoveType, PrintCheck, PrintLimits, ProcessorResult},
};
use orca_geometry::{BoundingBoxf3, Coord, Point, Point3, Polygon, Polyline3, Scale, diff};
use orca_plates::{BuildVolume, PathMove};
use orca_slicer::print::Print;
use orca_toolpath::{ExtrusionEntity, ExtrusionPath, ExtrusionRole};
use orca_wipetower::{TowerData, cone_base};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

/// The layers of a tower, each with the height at which it starts.
type TowerLayers = Vec<(f32, Vec<ExtrusionEntity>)>;

fn tower_path(points: impl IntoIterator<Item = Point>) -> ExtrusionEntity {
    let points: Vec<Point3> = points.into_iter().map(|p| p.with_z(0)).collect();
    let line = Polyline3 { points, ..Polyline3::default() };
    ExtrusionEntity::Path(ExtrusionPath::new(line, ExtrusionRole::WipeTower, 0., 0., 0.))
}

/// `FakeWipeTower::getTrueExtrusionLayersFromWipeTower` for a tower that knows its outer wall.
fn real_walls(data: &TowerData, at: Point) -> TowerLayers {
    let mut below = 0.;
    let layer = |(top, walls): &(f32, Vec<Vec<Point>>)| {
        let height = top - below;
        below = *top;
        (top - height, walls.iter().map(|wall| tower_path(wall.iter().map(|p| *p + at))).collect())
    };
    data.walls.iter().map(layer).collect()
}

/// `FakeWipeTower::getFakeExtrusionPathsFromWipeTower2`: the body as a pile of rectangles with lines through them.
fn simple_walls(
    data: &TowerData,
    layer_height: f32,
    angle: f32,
    cone_angle: f32,
    at: Point,
    scale: Scale,
) -> TowerLayers {
    let scaled = |v: f32| scale.scale(f64::from(v)) as Coord;
    let (w, brim) = (scaled(data.width), scaled(data.brim));
    let (width, depth, height) = (f64::from(data.width), f64::from(data.depth), data.height);
    let (cone, cone_scale) = cone_base(width, f64::from(height), depth, f64::from(cone_angle));
    let step = scale.scale(3.);
    let circle = |r: f64, more_x: f64, more_y: f64| {
        let angles = std::iter::successors(Some(0.), |a| Some(a + 2. * PI / 20.)).take_while(|a| *a < 2.01 * PI);
        tower_path(angles.map(|a: f64| {
            let (x, y) = (r * a.cos() / cone_scale * more_x, r * a.sin() * more_y);
            Point::new_scale(scale, width / 2. + x, depth / 2. + y)
        }))
    };
    let turn = |entity: &mut ExtrusionEntity| {
        if let ExtrusionEntity::Path(path) = entity {
            for p in &mut path.polyline.points {
                *p = (p.xy().rotated(f64::from(std::f32::consts::PI * angle / 180.)) + at).with_z(0);
            }
        }
    };
    let mut out = vec![];
    let (mut z, mut bottom) = (0f32, 0f32);
    while z < height {
        let (min, max) = if z == 0. {
            let min = Point::new(-brim, -brim);
            (min, Point::new(min.x + w + brim, min.y + scaled(data.depth) + brim))
        } else {
            let depths = &data.depths;
            let i = depths.windows(2).position(|p| z >= p[0].0 && z < p[1].0).unwrap_or(depths.len() - 1);
            let d = scaled(depths[i].1);
            let y = (-d / 2) as f64 + scale.scale(f64::from(depths[0].1 / 2.));
            let min = Point::rounded(0., y);
            (min, Point::new(min.x + w, min.y + d))
        };
        let mut paths = vec![tower_path([min, Point::new(max.x, min.y), max, Point::new(min.x, max.y), min])];
        let mut y = (min.y as f64 + step) as Coord;
        while y < max.y {
            paths.push(tower_path([Point::new(min.x, y), Point::new(max.x, y)]));
            y = (y as f64 + step) as Coord;
        }
        if cone > 0. {
            paths.push(circle(cone * f64::from(1. - z / height), 1., 1.));
            let mut ring = if z == 0. { data.brim } else { 0. };
            while ring > 0. {
                let b = f64::from(ring);
                paths.push(circle(cone, 1. + cone_scale * b / cone, 1. + b / cone));
                ring -= 3.;
            }
        }
        paths.iter_mut().for_each(turn);
        out.push((bottom, paths));
        bottom += layer_height;
        z += layer_height;
    }
    out
}

/// The bottom Z and names of the first conflicting pair. The prime tower is `WipeTower` and
/// comes first. `None` if no paths of different instances meet.
pub fn conflict<'a>(print: &'a Print, plate: &Plate) -> Option<(f32, [&'a str; 2])> {
    let settings = &print.settings;
    let (c, scale) = (&settings.config, settings.scale);
    let instances: usize = print.objects.iter().map(|o| o.instances.len()).sum();
    if instances <= 1 && plate.tower.is_none() {
        return None;
    }
    let mut tower_layers = vec![];
    let mut origin = Point::default();
    if let Some(tower) = &plate.tower {
        let data = &tower.data;
        let angle = c.wipe_tower_rotation_angle as f32;
        let [mut dx, mut dy] = data.rib_offset;
        if tower.kind == WipeTowerType::Type2 {
            let (sin, cos) = (std::f32::consts::PI * angle / 180.).sin_cos();
            (dx, dy) = (cos * dx - sin * dy, sin * dx + cos * dy);
        }
        let x = *get_at(&c.wipe_tower_x, settings.plate_index) as f32 + dx;
        let y = *get_at(&c.wipe_tower_y, settings.plate_index) as f32 + dy;
        let at = Point::new(scale.scale(f64::from(x)) as Coord, scale.scale(f64::from(y)) as Coord);
        tower_layers = if data.walls.is_empty() {
            let cone =
                if c.wipe_tower_wall_type == WipeTowerWallType::Cone { c.wipe_tower_cone_angle as f32 } else { 0. };
            simple_walls(data, c.initial_layer_print_height as f32, angle, cone, at, scale)
        } else {
            origin = Point::new_scale(scale, settings.origin[0], settings.origin[1]);
            real_walls(data, at)
        };
    }
    let tower: Vec<_> = tower_layers.iter().map(|(z, paths)| Layer { bottom_z: *z, entities: paths }).collect();
    let objects: Vec<[Vec<Layer>; 2]> = print
        .objects
        .iter()
        .map(|o| {
            let regions =
                o.layers.iter().flat_map(|l| l.regions.iter().map(move |r| ((l.print_z - l.height) as f32, r)));
            let paths = regions
                .flat_map(|(z, r)| [&r.perimeters, &r.fills].map(|c| Layer { bottom_z: z, entities: &c.entities }));
            let support = o
                .support_layers
                .iter()
                .map(|l| Layer { bottom_z: (l.print_z - l.height) as f32, entities: &l.fills.entities });
            [paths.collect(), support.collect()]
        })
        .collect();
    let mut buckets = vec![];
    if plate.tower.is_some() {
        buckets.push(Bucket { instance: None, shift: origin, layers: &tower });
    }
    let mut number = 0;
    for (object, layers) in print.objects.iter().zip(&objects) {
        for instance in &object.instances {
            buckets.extend(layers.iter().map(|l| Bucket { instance: Some(number), shift: instance.shift, layers: l }));
            number += 1;
        }
    }
    let ((first, second), height) = check(&buckets, scale)?;
    let names: Vec<&str> =
        print.objects.iter().flat_map(|o| o.instances.iter().map(|_| o.model.name.as_str())).collect();
    let name = |instance: Option<usize>| instance.map_or("WipeTower", |i| names[i]);
    Some((height, [name(first), name(second)]))
}

/// `Print::get_physical_unprintable_filaments`: for every nozzle the filaments that it is the first not to take.
fn unprintable(c: &PrintConfig, used: BTreeSet<usize>) -> Vec<Vec<usize>> {
    let nozzles = c.nozzle_diameter.len();
    let mut out = vec![vec![]; nozzles];
    if nozzles > 1 {
        for id in used {
            let allowed = *get_at(&c.filament_printable, id);
            if let Some(i) = (0..nozzles.min(32)).find(|i| allowed >> i & 1 == 0) {
                out[i].push(id);
            }
        }
    }
    out
}

/// Whether the paths stay where the nozzles can print. The `error_code` is 4 beside the bed and 8 too high, 1 and 2 the
/// same for one of several nozzles.
pub fn bed(print: &Print, export: &Export) -> PrintCheck {
    let (c, scale) = (&print.settings.config, print.settings.scale);
    let polygon = |area: &[[f64; 2]]| Polygon::new(area.iter().map(|p| Point::new_scale(scale, p[0], p[1])).collect());
    let bed = vec![polygon(&c.printable_area)];
    let exclusions: Vec<_> = c.extruder_printable_area.iter().map(|area| diff(&bed, &vec![polygon(area)])).collect();
    let forbidden = unprintable(c, export.filaments.used());
    let limits = PrintLimits {
        extruders: c.nozzle_diameter.len(),
        plate: &c.printable_area,
        height: c.printable_height,
        offset: [print.settings.origin[0], print.settings.origin[1]],
        exclusions: &exclusions,
        heights: &c.extruder_printable_height,
        filament_map: &c.filament_map,
        forbidden: &forbidden,
        scale,
    };
    export.result.check_multi_extruder_gcode_valid(c, &limits)
}

/// The finished slice information used by GLCanvas3D and PartPlate.
#[derive(Debug, Default, Deserialize, Serialize)]
pub struct PreviewCheck {
    pub error_code: u32,
    pub contained: bool,
    pub tool_height: bool,
    pub toolpath_outside: bool,
    pub area: BTreeMap<usize, Vec<(usize, i32)>>,
    pub height: BTreeMap<usize, Vec<(usize, i32)>>,
    pub first_layer_incompatible: Vec<usize>,
}

impl PreviewCheck {
    pub fn ready(&self) -> bool {
        self.error_code == 0 && self.first_layer_incompatible.is_empty()
    }
}

/// GCodeViewer::load and GLCanvas3D::_set_warning_notification_if_needed.
pub fn preview(print: &Print, export: &Export, bed: &PrintCheck) -> PreviewCheck {
    let c = &print.settings.config;
    let (contained, top) = preview_bounds(print, &export.result);
    let max = c.printable_height;
    let tool_height = !MachineFrameTransform::new(c).is_active() && top - max >= 1e-6;
    let toolpath_outside = !contained && max - top >= 1e-6;
    PreviewCheck {
        error_code: bed.error_code,
        contained,
        tool_height,
        toolpath_outside,
        area: bed.area.clone(),
        height: bed.height.clone(),
        first_layer_incompatible: export.first_layer_incompatible.clone(),
    }
}

fn preview_bounds(print: &Print, result: &ProcessorResult) -> (bool, f64) {
    let s = &print.settings;
    let c = &s.config;
    let is_belt = c.belt_printer && result.belt_tilt > 0.;
    let top = result.moves.last().and_then(|last| {
        result
            .moves
            .iter()
            .rev()
            .take_while(|m| m.layer_id == last.layer_id)
            .find(|m| m.kind == MoveType::Extrude && m.role != ExtrusionRole::Custom)
    });
    let z = top.map_or(0., |m| f64::from(if is_belt { m.print_z } else { m.position[2] }));
    let volume = BuildVolume::new(&c.printable_area, c.printable_height, &[], &[], s.scale);
    if is_belt {
        return (belt_paths_inside(print, result, volume.bbox), z);
    }
    let paths: Vec<_> = result
        .moves
        .iter()
        .filter(|m| m.kind == MoveType::Extrude && m.role != ExtrusionRole::Custom)
        .map(|m| PathMove {
            position: std::array::from_fn(|i| if i < 2 { m.position[i] - s.origin[i] as f32 } else { m.position[i] }),
            extrude: true,
            custom: false,
            width: m.width,
            height: m.height,
        })
        .collect();
    (paths.is_empty() || volume.all_paths_inside(&paths, Default::default(), true), z)
}

/// The designed belt preview restores the model frame before comparing its extrusion box.
fn belt_paths_inside(print: &Print, result: &ProcessorResult, mut bed: BoundingBoxf3) -> bool {
    let settings = &print.settings;
    let belt = settings.belt();
    let inverse = belt.build_gcode_back_transform();
    let point = |p: [f32; 3]| {
        let mut p = p.map(f64::from);
        p[2] -= f64::from(result.belt_z_origin);
        inverse.transform_point(p)
    };
    let mut model = BoundingBoxf3::default();
    for object in &print.objects {
        let bounds = object.model.bounding_box_exact();
        if bounds.defined {
            model.merge(bounds.min);
            model.merge(bounds.max);
        }
    }
    let mut anchor = [0.; 3];
    if model.defined {
        for body_only in [true, false] {
            let mut full = BoundingBoxf3::default();
            let mut clipped = BoundingBoxf3::default();
            let (mut count, mut kept) = (0, 0);
            for m in result.moves.iter().filter(|m| m.kind == MoveType::Extrude && m.layer_id >= 1) {
                use ExtrusionRole::*;
                if body_only && (m.role.is_support() || matches!(m.role, Skirt | Brim | WipeTower)) {
                    continue;
                }
                let p = point(m.position);
                count += 1;
                full.merge(p);
                if (model.min[1] - 10. ..=model.max[1] + 10.).contains(&p[1]) {
                    kept += 1;
                    clipped.merge(p);
                }
            }
            if count > 0 {
                let bounds = if kept * 2 >= count { clipped } else { full };
                anchor = std::array::from_fn(|i| model.min[i] - bounds.min[i]);
                break;
            }
        }
    }
    bed.offset(1.);
    if let Some((axis, max)) = belt.infinite_axis_edge() {
        if max {
            bed.max[axis] = f64::MAX;
        } else {
            bed.min[axis] = f64::MIN;
        }
    }
    result
        .moves
        .windows(2)
        .filter(|pair| {
            pair[1].kind == MoveType::Extrude && !matches!(pair[1].role, ExtrusionRole::Custom | ExtrusionRole::None)
        })
        .all(|pair| {
            pair.iter().all(|m| {
                let p = point(m.position);
                bed.contains(std::array::from_fn(|i| p[i] + anchor[i] - if i < 2 { settings.origin[i] } else { 0. }))
            })
        })
}
