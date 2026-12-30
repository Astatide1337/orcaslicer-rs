//! Generate supports from the typed slices and walls of a print object.
use crate::*;
use orca_config::enums::SupportType;
use orca_geometry::{EndType, ExPolygon, Polyline, SurfaceType, diff_pl, offset_lines};
use orca_slicer::print::{PrintObject, PrintSettings, Result};
use orca_toolpath::{ExtrusionEntity as Entity, ExtrusionRole as Role, FlowError, FlowRole};
use rayon::prelude::*;

/// Masks are indexed by object layer. Bridge edges are also indexed by region.
#[derive(Default)]
pub struct Annotations {
    pub blockers: Vec<Vec<Polygon>>,
    pub enforcers: Vec<Vec<Polygon>>,
    pub vertical: Vec<Vec<(orca_geometry::Point, orca_geometry::Point)>>,
    pub unsupported_edges: Vec<Vec<Vec<Polyline>>>,
    pub brim: Vec<Polygon>,
}

fn has_bridge(e: &Entity) -> bool {
    match e {
        Entity::Collection(c) => c.entities.iter().any(has_bridge),
        Entity::Loop(l) => {
            l.paths.iter().find(|p| p.role == Role::OverhangPerimeter && !p.polyline.points.is_empty()).is_some_and(
                |p| {
                    let pts = &p.polyline.points;
                    pts.len() >= if pts.first() == pts.last() { 3 } else { 2 }
                },
            )
        }
        _ => matches!(e.role(), Role::BridgeInfill | Role::InternalBridgeInfill),
    }
}

pub struct BridgeGeometry<'a> {
    pub perimeters: &'a [Polyline],
    pub surfaces: &'a [Polygon],
    pub unsupported: &'a [Polyline],
    pub nozzle: f32,
    pub perimeter_width: f32,
    pub bridge_width: f32,
}
impl BridgeGeometry<'_> {
    /// Keep support at unsupported bridge edges and under unanchored walls.
    pub fn mask(&self, below: &[ExPolygon]) -> Vec<Polygon> {
        let lower: Vec<_> = below.iter().flat_map(ExPolygon::contours).cloned().collect();
        let grown = offset(&lower, 0.5 * self.nozzle, Join::SQUARE);
        let mut bridges = vec![];
        for mut line in diff_pl(self.perimeters, &grown) {
            if !line.is_straight() {
                continue;
            }
            line.extend_start(self.perimeter_width.into());
            line.extend_end(self.perimeter_width.into());
            if [line.points[0], *line.points.last().unwrap()]
                .iter()
                .all(|&pt| below.iter().any(|ex| ex.contains(pt, false)))
            {
                bridges.extend(offset_lines(&line, 0.5 * self.bridge_width + 1000., Join::SQUARE, EndType::Butt, 0.));
            }
        }
        bridges = union(&bridges);
        bridges.extend_from_slice(self.surfaces);
        diff(&bridges, &offset_lines(self.unsupported, 1_200_000., Join::SQUARE, EndType::Butt, 0.))
    }
}

pub fn generate(print: &PrintSettings, o: &PrintObject, masks: &Annotations) -> Result<Vec<SupportLayer>> {
    generate_with_contours(print, o, masks, contour_layers(print, std::slice::from_ref(o)))
}

/// TreeSupport::draw_circles uses the tallest skirt and any brim on the entire plate.
pub fn contour_layers(print: &PrintSettings, objects: &[PrintObject]) -> usize {
    let pc = &print.config;
    let infinite = pc.draft_shield == orca_config::enums::DraftShield::Enabled && pc.skirt_loops > 0;
    let height = objects.iter().map(|o| o.layers.len()).max().unwrap_or(0);
    let skirt = if infinite { height } else { height.min(pc.skirt_height as usize) };
    skirt.max(usize::from(objects.iter().any(PrintObject::has_brim)))
}

pub fn generate_with_contours(
    print: &PrintSettings,
    o: &PrintObject,
    masks: &Annotations,
    contour_layers: usize,
) -> Result<Vec<SupportLayer>> {
    let object = &o.layers;
    if !o.has_support_material() || object.is_empty() {
        return Ok(vec![]);
    }
    let p = &o.slicing;
    let c = &o.config;
    let scale = print.scale;
    let extruders = o.object_filaments(print.config.filament_diameter.len(), o.has_brim());
    let ratios: Vec<_> = o.regions.all.iter().map(|r| r.config.bridge_flow).collect();
    let q = SupportParameters::new(
        &print.config,
        ObjectSettings {
            config: c,
            slicing: p,
            layers: object,
            extruders: &extruders,
            bridge_ratios: &ratios,
            scale,
            bambu: print.is_bbl_printer,
        },
    )?;
    if matches!(c.support_type, SupportType::Tree | SupportType::TreeAuto) {
        use orca_config::enums::SupportMaterialStyle;
        let areas = tree_overhangs(print, o, masks)?;

        if q.style != SupportMaterialStyle::TreeOrganic {
            let mut levels = plan_tree_layers(o, q.independent, contacts_with_floor(o, &areas, q.belt));
            if levels.iter().any(|l| !l.contacts.is_empty()) {
                drop_nodes(print, o, &mut levels)?;
                return crate::toolpaths::tree_columns(
                    print,
                    o,
                    &q,
                    &levels,
                    contour_layers,
                    &areas.into_iter().map(|l| l.sharp_slices).collect::<Vec<_>>(),
                );
            }
            return if p.has_raft() { Ok(crate::toolpaths::tree_raft(o, &q, &[])?) } else { Ok(vec![]) };
        }
        let mut q = q;
        q.sheath = true;
        // Organic generator layers, including the raft and intermediate infill,
        // use a local Z grid until the completed support is placed on the belt.
        if let Some(belt) = &mut q.belt {
            belt.shift -= o.belt_global_z;
        }
        let roofs = tree::organic_supports(print, o, &q, masks, &areas)?;
        let top: Vec<_> = roofs.contacts.into_values().collect();
        let mut mid = roofs.base;
        let bottom = roofs.bottom;
        let (interfaces, transitions) = q.project_interfaces(
            scale,
            &bottom,
            &top,
            &mut mid,
            roofs.interfaces.into_values().collect(),
            roofs.transitions.into_values().collect(),
        );
        return finish(print, o, masks, &q, Generated { bottom, top, mid, interfaces, transitions });
    }
    let nozzle = |id| {
        print.config.nozzle_diameter_for_filament(id, print.is_bbl_printer).ok_or(FlowError::Missing("nozzle_diameter"))
    };
    let width = scale.scale(c.line_width.abs_value(nozzle(c.support_interface_filament)?));
    let clearance: Vec<_> = o
        .regions
        .all
        .iter()
        .filter(|_| c.thick_bridges)
        .map(|r| BridgeClearance {
            height: r.bridging_height_average(&print.config),
            walls: r.config.detect_overhang_wall,
        })
        .collect();
    let mut sharp = vec![vec![]; object.len()];
    let mut areas = vec![vec![]; object.len()];
    let mut cantilevers = vec![vec![]; object.len()];
    let covered = if o.has_support() && c.support_on_build_plate_only { buildplate_covered(object) } else { vec![] };
    let surfaces: Vec<Vec<_>> = object
        .iter()
        .map(|l| {
            l.regions
                .iter()
                .flat_map(|r| &r.slices.surfaces)
                .filter(|s| s.surface_type == SurfaceType::Top)
                .flat_map(|s| s.expolygon.contours())
                .cloned()
                .collect()
        })
        .collect();
    let mut inputs = vec![];
    for (i, l) in object.iter().enumerate().skip(usize::from(!p.has_raft())) {
        if i > 0 && !o.has_support() {
            break;
        }
        let mut regions = vec![];
        for (j, r) in l.regions.iter().enumerate() {
            let width = o.flow(print, l, j, FlowRole::ExternalPerimeter)?.scaled_width(scale) as f32;
            let bridges = if i > 0 && c.bridge_no_support {
                let mut perimeters = vec![];
                for e in &r.perimeters.entities {
                    e.collect_polylines(&mut perimeters);
                }
                let fills: Vec<_> = r
                    .fill_surfaces
                    .surfaces
                    .iter()
                    .filter(|s| s.surface_type == SurfaceType::BottomBridge && s.bridge_angle >= 0.)
                    .flat_map(|s| s.expolygon.contours())
                    .cloned()
                    .collect();
                let flow = o.bridging_flow(print, l, j, FlowRole::Perimeter, c.thick_bridges)?;
                Some(
                    BridgeGeometry {
                        perimeters: &perimeters,
                        surfaces: &fills,
                        unsupported: masks.unsupported_edges.get(i).and_then(|ls| ls.get(j)).map_or(&[], Vec::as_slice),
                        nozzle: scale.scale(nozzle(o.regions.all[j].config.outer_wall_filament_id)?) as f32,
                        perimeter_width: width,
                        bridge_width: flow.scaled_width(scale).max(flow.scaled_spacing(scale)) as f32,
                    }
                    .mask(&object[i - 1].lslices),
                )
            } else {
                None
            };
            regions.push(Region {
                slices: r.slices.surfaces.iter().flat_map(|s| s.expolygon.contours()).cloned().collect(),
                raw: r.raw_slices.clone(),
                width,
                overlap: scale.scale(c.support_threshold_overlap.abs_value(scale.unscaled(width as i64))) as f32,
                bridges,
            });
        }
        inputs.push((i, regions));
    }
    let detectors: Vec<_> = inputs
        .iter()
        .map(|(i, regions)| {
            let i = *i;
            let detector = Detection {
                regions,
                blockers: masks.blockers.get(i).map_or(&[], Vec::as_slice),
                enforcers: masks.enforcers.get(i).map_or(&[], Vec::as_slice),
                covered: covered.get(i).map(Vec::as_slice),
                automatic: c.support_type == SupportType::NormalAuto,
                enforce: i < c.enforce_support_layers as usize,
                angle: c.support_threshold_angle,
                slope: q.slope,
                expansion: scale.scale(c.support_expansion) as f32,
                raft_expansion: scale.scale(c.raft_expansion) as f32,
            };
            (i, detector)
        })
        .collect();
    let detect = |(i, detector): &(usize, Detection)| {
        let i = *i;
        let (mut sharp, mut cantilevers) = (vec![], vec![]);
        let slices = &object[i].lslices;
        if i == 0 {
            sharp = slices
                .iter()
                .filter(|ex| {
                    let size = ex.extents().size();
                    size.x <= 6_000_000 || size.y <= 6_000_000
                })
                .cloned()
                .collect();
            let paths: Vec<_> = slices.iter().flat_map(ExPolygon::contours).cloned().collect();
            (i, orca_geometry::union_ex(&paths), sharp, cantilevers)
        } else {
            let lower = &object[i - 1];
            let paths: Vec<_> = lower.lslices.iter().flat_map(ExPolygon::contours).cloned().collect();
            let area = detector.overhangs(&paths, &lower.lslices, lower.height, &mut sharp, &mut cantilevers);
            (i, area, sharp, cantilevers)
        }
    };
    for (i, area, tails, unheld) in detectors.par_iter().map(detect).collect::<Vec<_>>() {
        (areas[i], sharp[i], cantilevers[i]) = (area, tails, unheld);
    }
    if c.support_type == SupportType::NormalAuto && o.has_support() {
        crate::base::propagate(object, width, &mut sharp, &masks.blockers, &mut areas);
    }
    if c.support_remove_small_overhang {
        crate::detect::remove_small(&mut areas, &sharp, &cantilevers, width);
    }
    let project = |(i, detector): (usize, Detection)| {
        let mut projected = vec![];
        let l = &object[i];
        let raw = areas[i].iter().flat_map(ExPolygon::contours).cloned().collect();
        let contact = detector.contacts(&l.lslices, i.checked_sub(1).map(|j| object[j].lslices.as_slice()), raw);
        if contact.contact.is_empty() && contact.overhang.is_empty() {
            return projected;
        }
        let bridge = (c.thick_bridges
            && l.regions.iter().any(|r| {
                r.perimeters.entities.iter().any(has_bridge)
                    || r.fill_surfaces.has(SurfaceType::BottomBridge) && r.fills.entities.iter().any(has_bridge)
            }))
        .then(|| {
            o.regions.all.iter().map(|r| r.bridging_height_average(&print.config)).sum::<f64>() / l.regions.len() as f64
        });
        let projection = Projection {
            bridges: &clearance,
            slicing: p,
            support: &q,
            object,
            covered: &covered,
            sharp: &sharp,
            surfaces: &surfaces,
        };
        for mut layer in top_contact_layers(p, object, i, q.independent, q.min_height, bridge) {
            layer.polygons = contact.contact.clone();
            let mut raw = contact.overhang.clone();
            raw.extend_from_slice(&contact.enforced);
            layer.overhang = Some(raw);
            if !contact.enforced.is_empty() {
                layer.enforcer = Some(contact.enforced.clone());
            }
            projection.fill_contact(&mut layer, &contact.margin, contact.min_width);
            projected.push(layer);
        }
        projected
    };
    let projected = detectors.into_par_iter().flat_map_iter(project).collect();
    let mut top = merge_contact_layers(projected, p.first_print_layer_height, q.min_height);
    if top.is_empty() {
        return Ok(vec![]);
    }
    let projection = Projection {
        bridges: &clearance,
        slicing: p,
        support: &q,
        object,
        covered: &covered,
        sharp: &sharp,
        surfaces: &surfaces,
    };
    let (bottom, areas) = projection.project_contacts(&top);
    let mut mid = intermediate_layers(p, object, &bottom, &mut top, !q.independent, q.min_height);
    crate::base::trim_by_object(p, object, &mut top, &sharp, q.gap_xy, &clearance);
    if let Some(belt) = q.belt {
        belt.trim(&mut top);
    }
    generate_base_layers(
        p,
        object,
        &bottom,
        &top,
        &mut mid,
        BaseAreas { bridges: &clearance, projected: &areas, sharp_tails: &sharp, gap_xy: q.gap_xy },
    );
    if let Some(belt) = q.belt {
        belt.trim(&mut mid);
    }
    trim_top_contacts(&bottom, &mut top);
    let (interfaces, transitions) = q.generate_interfaces(scale, &bottom, &top, &mut mid);
    finish(print, o, masks, &q, Generated { bottom, top, mid, interfaces, transitions })
}

#[derive(Default)]
struct Generated {
    bottom: Vec<GeneratorLayer>,
    top: Vec<GeneratorLayer>,
    mid: Vec<GeneratorLayer>,
    interfaces: Vec<GeneratorLayer>,
    transitions: Vec<GeneratorLayer>,
}

fn finish(
    print: &PrintSettings,
    o: &PrintObject,
    masks: &Annotations,
    q: &SupportParameters,
    generated: Generated,
) -> Result<Vec<SupportLayer>> {
    let Generated { mut bottom, mut top, mut mid, mut interfaces, mut transitions } = generated;
    let object = &o.layers;
    let c = &o.config;
    let p = &o.slicing;
    let scale = print.scale;
    let extruders = o.object_filaments(print.config.filament_diameter.len(), o.has_brim());
    let brim = if o.has_brim() && masks.brim.is_empty() {
        brim_mask(&object[0].lslices, c.brim_type, scale.scale(c.brim_object_gap) as f32)
    } else {
        masks.brim.clone()
    };
    let settings = RaftSettings {
        first_layer_gap: q.first_gap,
        expansion: c.raft_first_layer_expansion,
        scaled_width: q.first.scaled_width(scale),
        object: &object[0].lslices,
        brim: &brim,
    };
    let mut raft = raft_base(p, settings, &mut top, &mut interfaces, &mut transitions, &mut mid);
    let mut all: Vec<_> = raft
        .iter_mut()
        .chain(&mut bottom)
        .chain(&mut top)
        .chain(&mut mid)
        .chain(&mut interfaces)
        .map(|l| (l, false))
        .chain(transitions.iter_mut().map(|l| (l, true)))
        .collect();
    crate::bed::trim_exclusions(print, o, &extruders, &mut all);
    let mut installed = install_layers(&mut all);
    if q.style == orca_config::enums::SupportMaterialStyle::TreeOrganic
        && let Some(instance) = o.instances.first()
    {
        let bed = crate::bed::tree_bed(print, instance.shift);
        for (layer, _) in all {
            layer.polygons = orca_geometry::intersection(&layer.polygons, &bed);
            if let Some(belt) = q.belt {
                belt.trim(std::slice::from_mut(layer))
            }
        }
    }
    q.toolpaths(
        p,
        &mut installed,
        LayerGroups {
            raft: &raft,
            bottom: &mut bottom,
            top: &mut top,
            base: &mut mid,
            interfaces: &mut interfaces,
            transitions: &mut transitions,
        },
    )?;
    Ok(installed)
}

impl Annotations {
    /// Slice modifier volumes before appending projections of painted triangles.
    pub fn from_object(o: &PrintObject, scale: orca_geometry::Scale) -> Self {
        use orca_mesh::slicer::{MeshSlicingParams, MeshSlicingParamsEx, slice_mesh_ex, slice_mesh_slabs};
        use orca_model::{ModelVolumeType as Type, TriangleSelector};
        let zs: Vec<_> = o.layers.iter().map(|l| l.slice_z as f32).collect();
        let trafo = o.trafo_sliced(scale);
        let mut vertical = vec![vec![]; zs.len()];
        let mut masks = |kind, state| {
            let mut result: Vec<Vec<Polygon>> = vec![vec![]; zs.len()];
            let mut merge = vec![false; zs.len()];
            for v in o.model.volumes.iter().filter(|v| v.kind == kind) {
                let base = MeshSlicingParams { scale, trafo: trafo.compose(v.transform), ..Default::default() };
                let layers = slice_mesh_ex(&v.mesh, &zs, MeshSlicingParamsEx { base, ..Default::default() });
                for (i, layer) in layers.into_iter().enumerate() {
                    merge[i] |= !result[i].is_empty() && !layer.is_empty();
                    result[i].extend(layer.iter().flat_map(ExPolygon::contours).cloned());
                }
            }
            for (layer, merge) in result.iter_mut().zip(merge) {
                if merge {
                    *layer = union(layer);
                }
            }
            for v in
                o.model.volumes.iter().filter(|v| v.kind == Type::ModelPart && v.supported_facets.uses_state(state))
            {
                let (mesh, _) = TriangleSelector::new(&v.mesh, &v.supported_facets).get_facets_strict(state);
                if mesh.indices().is_empty() {
                    continue;
                }
                let params = MeshSlicingParams { scale, trafo: trafo.compose(v.transform), ..Default::default() };
                let slabs = slice_mesh_slabs(&mesh, &zs, params);
                if state == 1 {
                    use orca_geometry::Point;
                    for ([x, y, z], normal) in slabs.vertical_points {
                        let i = zs.partition_point(|&h| h < z);
                        if i > 0 && i < zs.len() {
                            vertical[i].push((
                                Point::new(x as i64, y as i64),
                                Point::new(scale.scaled(normal[0] as f64), scale.scaled(normal[1] as f64)),
                            ));
                        }
                    }
                }
                for (layer, paint) in result.iter_mut().zip(slabs.bottom) {
                    layer.extend(paint);
                }
            }
            result
        };
        let mut blockers = masks(Type::SupportBlocker, 2);
        if matches!(o.config.support_type, SupportType::Tree | SupportType::TreeAuto) {
            return Self { blockers, enforcers: masks(Type::SupportEnforcer, 1), vertical, ..Default::default() };
        }
        for ps in &mut blockers {
            if !ps.is_empty() {
                *ps = offset(&union(ps), (1000. * scale.scaled_epsilon()) as f32, Join::MITER);
            }
        }
        Self { blockers, enforcers: masks(Type::SupportEnforcer, 1), ..Default::default() }
    }
}
