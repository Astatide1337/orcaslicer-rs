//! Snapshot locations and the inline photo hook in GCode::_extrude.
use crate::exporter::Exporter;
use crate::layer::LayerToPrint;
use crate::tools::by_object;
use orca_config::enums::{PrinterStructure, TimelapseType};
use orca_gcode::timelapse::{Context, Object, TimelapsePosPicker};
use orca_geometry::{BoundingBox, Point, Polygon};
use orca_slicer::print::tool_ordering::WipingExtrusions;
use orca_toolpath::{ExtrusionEntity, ExtrusionPath, ExtrusionRole};

#[derive(Default)]
pub(crate) struct Photos {
    picker: Option<TimelapsePosPicker>,
    pub printed: Vec<usize>,
    farthest: Point,
    pub inline: bool,
}

#[derive(Default)]
struct Candidate {
    distance: i64,
    point: Point,
    tool: usize,
}
impl Candidate {
    fn consider(&mut self, path: &ExtrusionPath, shift: Point, tool: usize) {
        let mut update = |p: Point| {
            let p = p + shift;
            let distance = p.x * p.x + p.y * p.y;
            if distance > self.distance {
                *self = Self { distance, point: p, tool };
            }
        };
        let line = &path.polyline;
        if let Some(first) = line.fitting_result.first() {
            update(line.points[first.start].xy());
            for part in &line.fitting_result {
                if let Some(arc) = &part.arc {
                    update(arc.end);
                } else {
                    for p in &line.points[part.start..=part.end] {
                        update(p.xy());
                    }
                }
            }
        } else {
            for p in &line.points {
                update(p.xy());
            }
        }
    }
}

fn paths(entities: &[ExtrusionEntity], visit: &mut impl FnMut(&ExtrusionPath)) {
    for entity in entities {
        if let ExtrusionEntity::Collection(c) = entity {
            paths(&c.entities, visit);
        } else {
            entity.paths().iter().for_each(&mut *visit);
        }
    }
}

impl Exporter<'_> {
    fn picker(&self) -> TimelapsePosPicker {
        let objects: Vec<_> = self
            .print
            .objects
            .iter()
            .map(|o| {
                let instances = o
                    .instances
                    .iter()
                    .map(|i| o.model.instance_bounding_box(&o.model.instances[i.instance], false))
                    .collect();
                let s = &o.slicing;
                let raft_height = if s.has_raft() { s.raft_contact_top_z + s.gap_raft_object } else { 0. };
                Object { instances, raft_height }
            })
            .collect();
        let excluded: Vec<_> = self
            .print
            .settings
            .full_config
            .get_bed_excluded_area()
            .into_iter()
            .map(|ring| Polygon::new(ring.into_iter().map(|[x, y]| Point::new(x.into(), y.into())).collect()))
            .collect();
        let tower = self.plate.tower.as_ref().map_or_else(Polygon::default, |tower| {
            // The picker truncates the fake tower's position in mm before scaling its bounds.
            let [x, y] = self.frame().shift();
            let shift = Point::new_scale(self.scale, x.trunc().into(), y.trunc().into());
            let [a, b] =
                tower.data.bounds.map(|[x, y]| Point::rounded(self.scale.scale(x), self.scale.scale(y)) + shift);
            BoundingBox::new(a, b).polygon()
        });
        let [x, y] = self.writer.offset;
        TimelapsePosPicker::new(self.c, self.scale, Point::new(x as i64, y as i64), &objects, &excluded, &tower)
    }

    pub(crate) fn farthest_enabled(&self) -> bool {
        self.c.farthest_point_timelapse
            && self.c.timelapse_type == TimelapseType::Traditional
            && self.c.printer_structure != PrinterStructure::I3
    }

    pub(crate) fn snapshot_position(&mut self, inline: bool) -> (Point, bool) {
        let template = &self.c.time_lapse_gcode;
        let pick = !inline && (template.contains("timelapse_pos") || template.contains("has_timelapse_safe_pos"));
        let clear = template.contains("clear_to_x0");
        if !pick && !clear {
            return (Point::default(), false);
        }
        if self.state.photos.picker.is_none() {
            self.state.photos.picker = Some(self.picker());
        }
        let layer = self.current.unwrap();
        let [x, y, _] = self.writer.position;
        let [ox, oy, _] = self.print.settings.origin;
        let current_tool = self.tool();
        let enabled = self.farthest_enabled();
        let photos = &mut self.state.photos;
        let ctx = Context {
            position: Point::new_scale(self.scale, x, y),
            print_z: layer.print_z,
            // The layers of equal objects still belong to the first one, so the others count as neighbours of themselves.
            layer_object: self.print.objects[layer.object].shared.unwrap_or(layer.object),
            picture_tool: self.most_used_extruder,
            current_tool,
            printed: by_object(self.c).then_some(&photos.printed),
            farthest: enabled.then(|| photos.farthest - Point::rounded(self.scale.scale(ox), self.scale.scale(oy))),
        };
        let picker = photos.picker.as_mut().unwrap();
        (if pick { picker.pick(&ctx) } else { Point::default() }, clear && picker.clear_to_x0(&ctx))
    }

    // The non-Bambu layer-change template runs before this scan, so it sees the previous target.
    pub(crate) fn compute_farthest(
        &mut self,
        layers: &[LayerToPrint],
        tools: &crate::tools::LayerTools,
        wiping: Option<&WipingExtrusions>,
    ) {
        use ExtrusionRole::*;
        let used = crate::tools::filaments(&tools.extruders);
        let (mut wall, mut other) = (Candidate::default(), Candidate::default());
        for at in layers {
            let object = &self.print.objects[at.object];
            for instance in &object.instances {
                let shift = instance.shift;
                if let Some(layer) = at.layer {
                    for (region, r) in layer.regions.iter().zip(&object.regions.all) {
                        let c = &r.config;
                        paths(&region.perimeters.entities, &mut |p| {
                            if p.role == ExternalPerimeter {
                                wall.consider(
                                    p,
                                    shift,
                                    self.extruder_id((c.outer_wall_filament_id - 1) as usize),
                                );
                            }
                        });
                        paths(&region.fills.entities, &mut |p| {
                            let id = match p.role {
                                InternalInfill => c.sparse_infill_filament_id,
                                SolidInfill | TopSolidInfill => c.internal_solid_filament_id,
                                _ => return,
                            };
                            other.consider(p, shift, self.extruder_id((id - 1) as usize));
                        });
                    }
                }
                if let Some(s) = at.support.filter(|s| !s.fills.entities.is_empty()) {
                    let own = self.support_filaments(at.object, &s.fills, &used, wiping);
                    paths(&s.fills.entities, &mut |p| {
                        if matches!(p.role, SupportMaterial | SupportMaterialInterface | SupportTransition)
                            && let Some(&(f, _)) = own.iter().flatten().find(|(_, r)| {
                                *r == Mixed || *r == p.role || (*r == SupportMaterial && p.role == SupportTransition)
                            })
                        {
                            other.consider(p, shift, self.extruder_id(f));
                        }
                    });
                }
            }
        }
        let best = if wall.distance > 0 { wall } else { other };
        self.state.photos.farthest = best.point;
        self.state.photos.inline =
            best.distance > 0 && (self.c.nozzle_diameter.len() <= 1 || best.tool == self.most_used_extruder);
    }

    pub(crate) fn inline_photo(&mut self, out: &mut String, p: Point) {
        if !self.state.photos.inline || !self.photographs() {
            return;
        }
        let q = self.state.photos.farthest;
        let dx = self.scale.unscaled(p.x) + self.origin[0] - self.scale.unscaled(q.x);
        let dy = self.scale.unscaled(p.y) + self.origin[1] - self.scale.unscaled(q.y);
        if (dx * dx + dy * dy).sqrt() < 0.5 {
            let before = out.len();
            self.insert_timelapse(out, self.current.unwrap().print_z, true);
            self.state.photos.inline = out.len() == before;
        }
    }
}
