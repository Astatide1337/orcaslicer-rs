//! Virtual contacts between the model and the first printable branch layer.
use crate::{BeltFloor, Overhangs};
use orca_config::enums::SupportMaterialStyle;
use orca_geometry::*;
use orca_slicer::print::PrintObject;
use std::{collections::HashSet, slice::from_ref, sync::Arc};

#[derive(Clone, Debug)]
pub struct TreeContact {
    pub position: Point,
    pub print_z: f64,
    pub height: f64,
    pub radius: f64,
    pub distance_to_top: i32,
    pub roof_layers: i32,
    pub corner: bool,
    pub sharp: bool,
    pub polygon: bool,
    pub overhang: Arc<ExPolygon>,
}

fn grid(o: &PrintObject, step: f64) -> Vec<Point> {
    let (s, c) = (22.0_f64 / 180. * std::f64::consts::PI).sin_cos();
    let (x, y) = (o.size[0] / 2, o.size[1] / 2);
    let (a, b) = ((2 * x) as f64, (2 * y) as f64);
    let dx = (a * c + b * s).round() as i64 / 2;
    let dy = (a * s + b * c).round() as i64 / 2;
    let mut pts = vec![];
    let mut i = -dx;
    while i < dx {
        let mut j = -dy;
        while j < dy {
            let p = Point::new(i, j).rotated_cs(c, s);
            if p.x.abs() <= x && p.y.abs() <= y {
                pts.push(p)
            }
            j = (j as f64 + step) as i64;
        }
        i = (i as f64 + step) as i64;
    }
    pts
}

fn sample(ring: &Polygon, spread: f64, mut insert: impl FnMut(Point)) {
    let pts = &ring.points;
    let length = ring.length();
    if length <= 0. {
        return;
    }
    let mut t = 0.;
    let mut start = 0.;
    for (&a, &b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
        let end = start + a.distance_to(b);
        let delta = b - a;
        let (s, c) = (delta.y as f64).atan2(delta.x as f64).sin_cos();
        while t < 1. && t * length <= end {
            let d = t * length - start;
            insert(a + Point::new((d * c).round() as i64, (d * s).round() as i64));
            t += spread / length;
        }
        start = end;
    }
}

pub fn tree_contacts(o: &PrintObject, areas: &[Overhangs]) -> Vec<Vec<TreeContact>> {
    let c = &o.config;
    let scale = Scale::Standard;
    let mut gap = c.support_top_z_distance as f32 as f64;
    if gap > EPSILON {
        gap = gap.max(o.slicing.min_layer_height as f32 as f64)
    }
    let mut layers = vec![vec![]; o.layers.len()];
    if o.layers.len() <= (scale.scale(gap) / scale.scale(c.layer_height)).ceil() as usize + 2 {
        return layers;
    }
    let base = (c.tree_support_branch_diameter * 0.5).max(0.4);
    let r = scale.scaled(base);
    let spread = scale.scale(c.tree_support_branch_distance).max(1.);
    let grid = grid(o, spread.max(scale.scale(c.max_bridge_length) * 0.5));
    let belt = BeltFloor::new(&o.slicing, 0.);
    let hybrid = c.support_style == SupportMaterialStyle::TreeHybrid;
    let mut below = vec![];
    for (i, layer) in areas.iter().enumerate().skip(1) {
        if hybrid {
            let outlines = o.layers[i - 1].lslices.iter().flat_map(|x| x.simplify(200_000.)).collect::<Vec<_>>();
            below = if i == 1 { outlines } else { union_ex_pair(&below, &outlines) };
        }
        let mut seen = HashSet::new();
        let z = o.layers[i].print_z - o.layers[i].height;
        let nodes = &mut layers[i - 1];
        let regular = layer.detected.iter().chain(&layer.enforced).map(|e| (e, false));
        for (part, sharp) in regular.chain(layer.tails.iter().map(|e| (e, true))) {
            let mut insert = |p: Point, ex: &Arc<ExPolygon>, polygon: bool, corner: bool| {
                let key = Point::new(p.x / (r + 1), p.y / (r + 1));
                if belt.is_some_and(|b| z <= b.floor_z(p)) || (!seen.insert(key) && !polygon) {
                    return;
                }
                let radius = ex.extents().radius() * scale.factor();
                let node = TreeContact {
                    position: p,
                    print_z: z,
                    height: gap,
                    radius: if polygon { radius } else { radius.clamp(0.4, base) },
                    distance_to_top: -i32::from(gap != 0.),
                    roof_layers: if polygon || (!sharp && ex.area() > 1e12) {
                        c.support_interface_top_layers
                    } else {
                        0
                    },
                    corner,
                    sharp,
                    polygon,
                    overhang: ex.clone(),
                };
                // The hybrid polygon is appended by both the insertion and split steps.
                if polygon {
                    nodes.push(node.clone())
                }
                nodes.push(node);
            };
            let mut circles = vec![part.clone()];
            if hybrid && !sharp && part.area() > 1e14 {
                let near = offset_ex(&intersection_ex(from_ref(part), &below), r as f32, Join::MITER);
                let far = diff_ex(from_ref(part), &near);
                if far.iter().map(ExPolygon::area).sum::<f64>() > 1e14 {
                    for ex in far {
                        insert(ex.extents().center(), &Arc::new(ex), true, false)
                    }
                    circles = near;
                }
            }
            for ex in circles.into_iter().map(Arc::new) {
                let pts = &ex.contour.points;
                let n = pts.len();
                for (j, &p) in pts.iter().enumerate() {
                    let a = p - pts[(j + n - 1) % n];
                    let b = p - pts[(j + 1) % n];
                    if a.dot(b) / (a.norm_squared().sqrt() * b.norm_squared().sqrt()) > -0.7 {
                        insert(p, &ex, false, true);
                    }
                }
                for ring in ex.contours() {
                    sample(ring, spread, |p| insert(p, &ex, false, false))
                }
                if !sharp {
                    let inside = offset_ex(from_ref(ex.as_ref()), -(r as f32), Join::MITER);
                    for &p in &grid {
                        if inside.iter().any(|x| x.contains(p, true)) {
                            insert(p, &ex, false, false)
                        }
                    }
                }
            }
        }
    }
    layers
}

pub struct TreeLevel {
    pub print_z: f64,
    pub height: f64,
    pub object_layer: usize,
    pub contacts: Vec<TreeContact>,
}

pub fn plan_tree_layers(o: &PrintObject, independent: bool, contacts: Vec<Vec<TreeContact>>) -> Vec<TreeLevel> {
    let Some(first) = o.layers.first() else { return vec![] };
    let mut levels = vec![];
    if independent {
        let mut bounds = vec![];
        for node in contacts.iter().skip(1).filter_map(|v| v.first()) {
            bounds.extend([node.print_z, (node.print_z - node.height).max(first.print_z)]);
        }
        bounds.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut prev = first.print_z;
        let mut index = 0;
        levels.push(TreeLevel { print_z: prev, height: first.height, object_layer: 0, contacts: vec![] });
        for z in bounds {
            let dist = z - prev;
            if dist < o.slicing.min_layer_height - EPSILON {
                continue;
            }
            let steps = (dist / o.slicing.max_support_layer_height).ceil() as usize;
            let height = dist / steps as f64;
            let mut print_z = prev;
            for _ in 0..steps {
                print_z += height;
                while index < o.layers.len() && (o.layers[index].print_z as f32 as f64) < print_z - height / 2. {
                    index += 1
                }
                levels.push(TreeLevel { print_z, height, object_layer: index, contacts: vec![] });
            }
            prev = z;
        }
    } else {
        levels.extend(o.layers.iter().enumerate().map(|(i, l)| TreeLevel {
            print_z: l.print_z,
            height: l.height,
            object_layer: i,
            contacts: vec![],
        }));
    }
    for layer in contacts {
        let Some(node) = layer.first() else { continue };
        let z = node.print_z;
        let mut i = levels.partition_point(|l| l.print_z < z).min(levels.len() - 1);
        if i > 0 && (levels[i - 1].print_z - z).abs() <= (levels[i].print_z - z).abs() {
            i -= 1
        }
        levels[i].contacts.extend(layer);
    }
    for i in 0..levels.len() {
        let Some(node) = levels[i].contacts.first() else { continue };
        let new_height = levels[i].height;
        if (node.height - new_height).abs() < EPSILON
            || (o.config.support_top_z_distance < EPSILON && node.height < EPSILON)
        {
            continue;
        }
        let mut gap = 0.;
        let mut count = 0;
        for layer in levels[..=i].iter().rev().filter(|l| l.height > EPSILON) {
            gap += layer.height;
            count += 1;
            if gap > node.height - EPSILON {
                break;
            }
        }
        for node in &mut levels[i].contacts {
            node.height = new_height;
            node.distance_to_top = -count;
        }
    }
    levels
}
