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

#[test]
fn bodies_are_numbered_per_instance_and_modifiers_do_not_add_bodies() {
    use orca_mesh::its_make_cube;
    use orca_model::Model;
    let mut model = Model::default();
    let object = model.add_object();
    object.name = "pair".into();
    for (x, kind) in
        [(0., ModelVolumeType::ModelPart), (20., ModelVolumeType::ModelPart), (1., ModelVolumeType::ParameterModifier)]
    {
        let mut mesh = its_make_cube(5., 5., 1.);
        mesh.translate([x, 0., 0.]);
        object.add_volume(mesh, kind);
    }
    for x in [0., 50.] {
        object.add_instance(Default::default()).transform.set_offset([x, 0., 0.]);
    }
    let mut print = Print::default();
    print.apply(model, orca_config::DynamicConfig::full_print_config()).unwrap();
    for o in &mut print.objects {
        o.slice(&print.settings).unwrap();
    }
    let mut processor = GCodeProcessor::new(print.settings.config.clone());
    install(&mut processor, &print);
    let locator = processor.mass_locator.as_mut().unwrap();
    for i in 0..2 {
        let mass = &processor.result.object_masses[i];
        assert!(mass.assembly);
        assert_eq!(mass.instance, Some(i as i32));
        let x = i as f64 * 50.;
        let (a, b) = (locator([x + 2., 2., 0.2], false), locator([x + 22., 2., 0.2], false));
        assert_eq!((a.0, b.0), (Some(i), Some(i)));
        let mut ids = [a.1.unwrap(), b.1.unwrap()];
        ids.sort();
        assert_eq!(ids, [2 * i, 2 * i + 1]);
        assert_eq!(locator([x + 12., 2., 0.2], false), (None, None));
        assert_eq!(locator([x + 12., 2., 0.2], true), (Some(i), None));
        assert_eq!(locator([x + 2., 2., 1.01], false), (None, None));
    }

    processor.process_buffer("M83\n;LAYER_CHANGE\n;HEIGHT:0.2\n;TYPE:Outer wall\nG1 X1 Y2 Z0.2 F1200\n");
    for x in [1, 21, 51, 71] {
        processor.process_buffer(&format!("G1 X{x}\nG1 X{} E1\n", x + 2));
    }
    processor.process_buffer(";LAYER_CHANGE\nG1 Z0.4\n;TYPE:Support\nG1 X74 E1\n;TYPE:Brim\nG1 X75 E1\n");
    let result = processor.finalize();
    let bead = result.body_masses[0].total();
    assert!(bead.mass > 0.);
    assert_eq!(result.body_masses.len(), 4);
    for body in &result.body_masses {
        assert_eq!(body.total().mass, bead.mass);
    }
    for object in &result.object_masses {
        assert_eq!(object.total().mass, 2. * bead.mass);
    }
    assert_eq!(result.support_masses[0].total().volume, 0.);
    assert_eq!(result.support_masses[1].total().volume, bead.volume);
    assert_eq!(result.plate_mass.layers[0].volume, 4. * bead.volume);
    assert_eq!(result.plate_mass.total().volume, 6. * bead.volume);
    let usage = &result.filament.usage.objects;
    assert_eq!(usage[1].instance, 1);
    assert_eq!(usage[1].support_mass, bead.mass);
    assert_eq!(usage[0].mass, 2. * bead.mass);
}
