//! GCode.cpp set_mass_locator. Locate the midpoint of a bead at nozzle height.
use orca_gcode::processor::{GCodeProcessor, ObjectMass};
use orca_geometry::{BoundingBox, ExPolygon, Point};
use orca_model::ModelVolumeType;
use orca_slicer::print::{Print, connected_bodies};

struct Island {
    bounds: BoundingBox,
    shape: ExPolygon,
    alone: bool,
    body: Option<usize>,
}
impl Island {
    fn holds(&self, p: Point, crowded: bool) -> bool {
        self.bounds.contains(p) && (self.alone && !crowded || self.shape.contains(p, true))
    }
}
struct CopyLocation {
    shift: Point,
    footprint: BoundingBox,
    crowded: bool,
    first_body: usize,
    object: usize,
}
struct Object {
    copies: Vec<CopyLocation>,
    layers: Vec<(f64, Vec<Island>)>,
}

pub fn install(processor: &mut GCodeProcessor, print: &Print) {
    let scale = print.settings.scale;
    let mut objects = Vec::new();
    let mut footprints = Vec::new();
    let mut next_body = 0;
    for o in print.objects.iter().filter(|o| !o.layers.is_empty()) {
        let volumes = &o.model.volumes;
        let assembly = volumes.iter().filter(|v| v.is_model_part()).count() > 1
            || volumes.iter().any(|v| v.kind == ModelVolumeType::NegativeVolume);
        let (count, ids) = if !assembly {
            (0, vec![])
        } else if !o.separated_body_bboxes.is_empty()
            && o.layers.iter().all(|l| l.lslices.len() == l.lslices_separated_component_ids.len())
        {
            (
                o.separated_body_bboxes.len(),
                o.layers.iter().map(|l| l.lslices_separated_component_ids.clone()).collect(),
            )
        } else {
            connected_bodies(&o.layers.iter().map(|l| l.lslices.as_slice()).collect::<Vec<_>>())
        };
        let mut footprint = BoundingBox::default();
        let layers = o
            .layers
            .iter()
            .enumerate()
            .map(|(z, l)| {
                let mut islands: Vec<_> = l
                    .lslices
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let mut bounds = BoundingBox::from_points(&s.contour.points, false);
                        bounds.offset(scale.scaled(1.) as f64);
                        footprint.merge_box(bounds);
                        Island { bounds, shape: s.clone(), alone: true, body: (count > 1).then(|| ids[z][i]) }
                    })
                    .collect();
                if count > 1 {
                    let mut order: Vec<_> = (0..islands.len()).collect();
                    order.sort_unstable_by_key(|&i| islands[i].bounds.min.x);
                    for (n, &i) in order.iter().enumerate() {
                        for &j in &order[n + 1..] {
                            if islands[j].bounds.min.x > islands[i].bounds.max.x {
                                break;
                            }
                            if islands[i].bounds.overlap(islands[j].bounds) {
                                islands[i].alone = false;
                                islands[j].alone = false;
                            }
                        }
                    }
                }
                (l.print_z, islands)
            })
            .collect();
        let copies = o
            .instances
            .iter()
            .map(|inst| {
                let mut moved = footprint;
                moved.translate(inst.shift);
                let object = footprints.len();
                footprints.push(moved);
                processor.result.object_masses.push(ObjectMass {
                    name: o.model.name.clone(),
                    assembly,
                    instance: Some(inst.instance as i32),
                    ..Default::default()
                });
                let first_body = next_body;
                if count > 1 {
                    next_body += count;
                }
                CopyLocation { shift: inst.shift, footprint: moved, crowded: false, object, first_body }
            })
            .collect();
        objects.push(Object { layers, copies });
    }
    if objects.is_empty() {
        return;
    }
    for copy in objects.iter_mut().flat_map(|o| &mut o.copies) {
        copy.crowded = footprints.iter().enumerate().any(|(i, b)| i != copy.object && b.overlap(copy.footprint));
    }
    let mut last: Option<(usize, usize, usize, usize)> = None;
    processor.mass_locator = Some(Box::new(move |[x, y, z], support| {
        let p = Point::new(scale.scaled(x), scale.scaled(y));
        if support {
            // Prefer containing footprints, breaking ties by distance to the center.
            let key = |b: &BoundingBox| {
                if b.contains(p) {
                    (false, (b.center() - p).norm_squared())
                } else {
                    let q = Point::new(p.x.clamp(b.min.x, b.max.x), p.y.clamp(b.min.y, b.max.y));
                    (true, (q - p).norm_squared())
                }
            };
            return (
                footprints.iter().enumerate().min_by(|a, b| key(a.1).partial_cmp(&key(b.1)).unwrap()).map(|(i, _)| i),
                None,
            );
        }
        let location = |(o, c, l, i): (usize, usize, usize, usize)| {
            let copy = &objects[o].copies[c];
            (Some(copy.object), objects[o].layers[l].1[i].body.map(|b| copy.first_body + b))
        };
        let z = z - 0.002;
        if let Some(hit @ (o, c, l, i)) = last {
            let layers = &objects[o].layers;
            let copy = &objects[o].copies[c];
            if layers[l].0 >= z && (l == 0 || layers[l - 1].0 < z) && layers[l].1[i].holds(p - copy.shift, copy.crowded)
            {
                return location(hit);
            }
        }
        let mut nearest = None;
        let mut best = f64::MAX;
        for (o, obj) in objects.iter().enumerate() {
            let l = obj.layers.partition_point(|(h, _)| *h < z);
            let Some((_, islands)) = obj.layers.get(l) else { continue };
            for (c, copy) in obj.copies.iter().enumerate() {
                let q = p - copy.shift;
                let mut local = None;
                let mut distance = f64::MAX;
                for (i, s) in islands.iter().enumerate().filter(|(_, s)| s.bounds.contains(q)) {
                    let hit = (o, c, l, i);
                    if s.holds(q, copy.crowded) {
                        last = Some(hit);
                        return location(hit);
                    }
                    let d = (s.shape.point_projection(q) - q).norm_squared();
                    if d < distance {
                        distance = d;
                        local = Some(hit);
                    }
                }
                if let Some(hit) = local {
                    if distance == 0. || !copy.crowded {
                        last = local;
                        return location(hit);
                    }
                    if distance < best {
                        best = distance;
                        nearest = local;
                    }
                }
            }
        }
        if nearest.is_some() {
            last = nearest;
        }
        nearest.map_or((None, None), location)
    }));
}
