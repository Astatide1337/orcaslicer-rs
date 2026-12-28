//! Virtual contacts between the model and the first printable branch layer.
use crate::{BeltFloor, Overhangs};
use orca_config::enums::SupportMaterialStyle;
use orca_geometry::*;
use orca_slicer::print::PrintObject;
use std::{collections::HashSet, slice::from_ref, sync::Arc};

#[derive(Clone, Debug)]
pub struct TreeContact {
    pub position: Point,
    pub movement: Point,
    pub skin_direction: Point,
    pub smoothed: bool,
    pub print_z: f64,
    pub height: f64,
    pub radius: f64,
    pub distance_to_top: i32,
    pub distance_mm: f64,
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
    contacts_with_floor(o, areas, BeltFloor::new(&o.slicing, 0.))
}
pub(crate) fn contacts_with_floor(
    o: &PrintObject,
    areas: &[Overhangs],
    belt: Option<BeltFloor>,
) -> Vec<Vec<TreeContact>> {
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
                    movement: Point::default(),
                    skin_direction: Point::default(),
                    smoothed: false,
                    position: p,
                    print_z: z,
                    height: gap,
                    radius: if polygon { radius } else { radius.clamp(0.4, base) },
                    distance_mm: 0.,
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
        for &(position, skin_direction) in &layer.vertical {
            let key = Point::new(position.x / (r + 1), position.y / (r + 1));
            if belt.is_some_and(|b| z <= b.floor_z(position)) || !seen.insert(key) {
                continue;
            }
            nodes.push(TreeContact {
                position,
                skin_direction,
                movement: Point::default(),
                smoothed: false,
                print_z: z,
                height: gap,
                radius: 0.,
                distance_mm: 0.,
                distance_to_top: -i32::from(gap != 0.),
                roof_layers: c.support_interface_top_layers,
                corner: false,
                sharp: true,
                polygon: false,
                overhang: Arc::new(ExPolygon::default()),
            })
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

/// Propagate the polygon columns of a hybrid tree through successive object slices.
pub fn drop_polygon_nodes(o: &PrintObject, levels: &mut [TreeLevel]) -> orca_slicer::print::Result<()> {
    use orca_slicer::print::Error;
    if levels.iter().flat_map(|l| &l.contacts).any(|n| !n.polygon) {
        return Err(Error::Slicing("Polygon-only drop received a circular branch".into()));
    }
    drop_columns(o, levels, BeltFloor::new(&o.slicing, 0.))
}
pub(crate) fn drop_columns(
    o: &PrintObject,
    levels: &mut [TreeLevel],
    belt: Option<BeltFloor>,
) -> orca_slicer::print::Result<()> {
    let growth = (o.config.tree_support_branch_diameter_angle * std::f64::consts::PI / 180.)
        .clamp(0., std::f64::consts::FRAC_PI_2 - EPSILON);
    let xy = Scale::Standard.scale(o.config.support_object_xy_distance) as f32;
    let mut parents = vec![Vec::new(); levels.len()];
    for i in (1..levels.len()).rev() {
        let (lower, upper) = levels.split_at_mut(i);
        let dst = &mut lower[i - 1];
        let src = &upper[0];
        if src.contacts.is_empty() {
            continue;
        }
        let outlines = o.layers[dst.object_layer].lslices.iter().flat_map(|x| x.simplify(200_000.)).collect::<Vec<_>>();
        let collision =
            offset_ex(&outlines, xy, Join::MITER).iter().flat_map(|x| x.simplify(200_000.)).collect::<Vec<_>>();
        parents[i - 1].resize(dst.contacts.len(), None);
        let mut seen = HashSet::new();
        for (idx, parent) in src.contacts.iter().enumerate().rev() {
            if !seen.insert(parent.position) {
                continue;
            }
            for poly in diff_ex_clipped(from_ref(parent.overhang.as_ref()), &collision, Safety::None, Scale::Standard) {
                if belt.is_some_and(|b| b.polygon_landed(&poly, dst.print_z)) {
                    continue;
                }
                let Some(position) = poly.contour.centroid() else { continue };
                let distance = parent.distance_mm + parent.height;
                dst.contacts.push(TreeContact {
                    movement: position - parent.position,
                    skin_direction: Point::default(),
                    smoothed: false,
                    position,
                    print_z: dst.print_z,
                    height: dst.height,
                    radius: parent.radius + (distance - parent.distance_mm) * growth,
                    distance_mm: distance,
                    distance_to_top: parent.distance_to_top + 1,
                    roof_layers: parent.roof_layers - i32::from(parent.distance_to_top >= 0),
                    corner: false,
                    sharp: false,
                    polygon: true,
                    overhang: Arc::new(poly),
                });
                parents[i - 1].push(Some(idx));
            }
        }
    }
    let mut processed = HashSet::new();
    for i in 0..levels.len() {
        for j in 0..levels[i].contacts.len() {
            let mut path = vec![];
            let mut k = j;
            for (level, links) in parents.iter().enumerate().skip(i) {
                if processed.contains(&(level, k)) {
                    break;
                }
                let n = &levels[level].contacts[k];
                path.push((k, n.position, n.radius));
                let Some(&Some(parent)) = links.get(k) else { break };
                k = parent;
            }
            if path.len() < 3 {
                continue;
            }
            let mut next = path.clone();
            for _ in 0..100 {
                for k in 1..path.len() - 1 {
                    let sum = path[k - 1].1 + path[k].1 + path[k + 1].1;
                    next[k].1 = Point::new(sum.x / 3, sum.y / 3);
                    next[k].2 = (path[k - 1].2 + path[k].2 + path[k + 1].2) / 3.;
                }
                std::mem::swap(&mut path, &mut next);
            }
            for k in 1..path.len() - 1 {
                let (index, point, radius) = path[k];
                let node = &mut levels[i + k].contacts[index];
                node.position = point;
                node.radius = radius;
                processed.insert((i + k, index));
            }
        }
    }
    Ok(())
}
