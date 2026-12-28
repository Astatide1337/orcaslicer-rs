//! Grows top, bottom and bridge surfaces into the infill around them, from LayerRegion.cpp.
use super::perimeters::polygons;
use super::{PrintObject, PrintSettings, Result};
use orca_clipper2::libstdcxx_sort::sort_by;
use orca_geometry::{
    ExPolygon, Extents, Join, MultiPoint, Polygon, Polyline, RegionExpansion, RegionExpansionParameters, Scale,
    Surface, SurfaceCollection, SurfaceType, WaveSeed, clip_all_to_bbox, closing_ex, diff_ex, diff_pl, intersection,
    merge_expansions_into_expolygons, offset, propagate_waves, propagate_waves_ex, union_ex, union_ex_pair, wave_seeds,
};
use orca_perimeters::bridging_direction_from_edges;
use orca_toolpath::FlowRole;
use std::f64::consts::PI;

/// Surfaces that others may grow into.
struct Zone {
    expolygons: Vec<ExPolygon>,
    parameters: RegionExpansionParameters,
}
struct Bridge {
    expolygon: ExPolygon,
    /// The bridge that this one was merged into, or itself.
    group: usize,
    angle: f64,
}

fn root(bridges: &[Bridge], mut i: usize) -> usize {
    while bridges[i].group != i {
        i = bridges[i].group;
    }
    i
}

/// Grows the surfaces of one type and takes their new area from the zones.
fn expand(src: Vec<ExPolygon>, kind: SurfaceType, zones: &mut [Zone], closing: f32, bridge_angle: f64) -> Vec<Surface> {
    if src.is_empty() {
        return vec![];
    }
    let mut first = 0;
    let mut expansions = vec![];
    let mut touched = vec![];
    for zone in &*zones {
        let seeds = wave_seeds(&src, &zone.expolygons, zone.parameters.tiny_expansion);
        let own = propagate_waves(&seeds, &zone.expolygons, &zone.parameters);
        touched.push(!own.is_empty());
        expansions.extend(own.into_iter().map(|e| RegionExpansion { boundary: e.boundary + first, ..e }));
        first += zone.expolygons.len();
    }
    // Small gaps next to regularized shells would stay empty.
    let expanded = closing_ex(&merge_expansions_into_expolygons(src, expansions), closing, closing, Join::MITER);
    for (zone, _) in zones.iter_mut().zip(touched).filter(|(_, touched)| *touched) {
        zone.expolygons = diff_ex(&zone.expolygons, &expanded);
    }
    let template = Surface { surface_type: kind, bridge_angle, ..Surface::default() };
    expanded.into_iter().map(|e| template.with_expolygon(e)).collect()
}

/// Grows bridges onto their anchors, merges those that meet there and finds the direction of each.
fn expand_bridges(
    src: Vec<ExPolygon>,
    zones: &mut [Zone],
    closing: f32,
    other_anchors: &[Polygon],
    scale: Scale,
) -> Vec<Surface> {
    if src.is_empty() {
        return vec![];
    }
    let mut anchors: Vec<WaveSeed> = vec![];
    let mut expansions: Vec<RegionExpansion<ExPolygon>> = vec![];
    let mut touched = vec![];
    let mut first = 0;
    for zone in &*zones {
        let seeds = wave_seeds(&src, &zone.expolygons, zone.parameters.tiny_expansion);
        let own = propagate_waves_ex(&seeds, &zone.expolygons, &zone.parameters);
        touched.push(!own.is_empty());
        anchors.extend(seeds.into_iter().map(|s| WaveSeed { boundary: s.boundary + first, ..s }));
        expansions.extend(own.into_iter().map(|e| RegionExpansion { boundary: e.boundary + first, ..e }));
        first += zone.expolygons.len();
    }

    let mut bridges: Vec<_> =
        src.into_iter().enumerate().map(|(group, expolygon)| Bridge { expolygon, group, angle: -1. }).collect();
    for shared in expansions.chunk_by(|a, b| a.boundary == b.boundary) {
        let bboxes: Vec<_> = shared.iter().map(|e| std::slice::from_ref(&e.area.contour).extents()).collect();
        for i in 0..shared.len() {
            for j in i + 1..shared.len() {
                let (a, b) = (&shared[i], &shared[j]);
                if a.src != b.src
                    && bboxes[i].overlap(bboxes[j])
                    && !intersection(&a.area.contour, &b.area.contour).is_empty()
                {
                    let (a, b) = (root(&bridges, a.src), root(&bridges, b.src));
                    bridges[a.max(b)].group = a.min(b);
                }
            }
        }
    }

    sort_by(&mut anchors, |a, b| (a.src, a.boundary).cmp(&(b.src, b.boundary)));
    let boundaries: Vec<_> = zones.iter().flat_map(|z| &z.expolygons).collect();
    let mut own_anchors = anchors.chunk_by(|a, b| a.src == b.src).peekable();
    for (i, bridge) in bridges.iter_mut().enumerate() {
        let mut near = bridge.expolygon.extents();
        near.offset(scale.scaled_epsilon() * 2.);
        let mut areas = clip_all_to_bbox(other_anchors, near, false);
        if let Some(own) = own_anchors.next_if(|own| own[0].src == i) {
            for shared in own.chunk_by(|a, b| a.boundary == b.boundary) {
                areas.extend(boundaries[shared[0].boundary].contours().cloned());
            }
        }
        let outline = polygons([&bridge.expolygon]);
        let closed = |p: &Polygon| Polyline::new(p.points.iter().chain(p.points.first()).copied().collect());
        let edges: Vec<_> = outline.iter().map(closed).collect();
        let free = diff_pl(&edges, &offset(&areas, scale.scaled_epsilon() as f32, Join::MITER));
        let lines: Vec<_> = free.iter().flat_map(|l| l.lines()).collect();
        let ([x, y], _) = bridging_direction_from_edges(&lines, &outline, scale);
        bridge.angle = PI + y.atan2(x);
    }

    sort_by(&mut expansions, |a, b| (a.src, a.boundary).cmp(&(b.src, b.boundary)));
    let mut out = vec![];
    for head in 0..bridges.len() {
        if root(&bridges, head) != head {
            continue;
        }
        let mut merged = vec![];
        for i in (head..bridges.len()).filter(|&i| root(&bridges, i) == head) {
            merged.extend(polygons([&bridges[i].expolygon]));
            let own = expansions[expansions.partition_point(|e| e.src < i)..].iter().take_while(|e| e.src == i);
            merged.extend(polygons(own.map(|e| &e.area)));
        }
        let template = Surface {
            surface_type: SurfaceType::BottomBridge,
            bridge_angle: bridges[head].angle,
            ..Surface::default()
        };
        out.extend(closing_ex(&merged, closing, closing, Join::MITER).into_iter().map(|e| template.with_expolygon(e)));
    }
    for (zone, _) in zones.iter_mut().zip(touched).filter(|(_, touched)| *touched) {
        zone.expolygons = diff_ex(&zone.expolygons, &out);
    }
    out
}

impl PrintObject {
    pub fn process_external_surfaces(&mut self, print: &PrintSettings) -> Result<()> {
        self.change_fill_surfaces(|this, layer, region| this.expand_external_surfaces(print, layer, region).map(Some))
    }

    fn expand_external_surfaces(
        &self,
        print: &PrintSettings,
        layer_index: usize,
        region: usize,
    ) -> Result<SurfaceCollection> {
        use SurfaceType::{Bottom, BottomBridge, Internal, InternalSolid, Top};
        let scale = print.scale;
        let layer = &self.layers[layer_index];
        let config = &self.regions.all[region].config;
        let flow = |role| self.flow(print, layer, region, role);
        let epsilon = scale.scaled_epsilon() as f32;
        let (mut walls, mut spacing) = (epsilon, epsilon);
        if config.wall_loops > 0 {
            let outer = flow(FlowRole::ExternalPerimeter)?;
            let inner = flow(FlowRole::Perimeter)?.scaled_spacing(scale);
            walls = 0.5 * outer.scaled_width(scale) as f32 + outer.scaled_spacing(scale) as f32;
            walls += (inner * i64::from(config.wall_loops - 1)) as f32;
            spacing = inner as f32;
        }
        let into = |full| RegionExpansionParameters::new(full, scale.scale(0.1) as f32, 5, scale);
        let into_solid = into((f64::from(walls) * 2f64.sqrt()) as f32);
        let into_sparse = into(spacing);
        let closing = 0.55f32 * 0.65 * 1.05 * flow(FlowRole::SolidInfill)?.scaled_spacing(scale) as f32;

        let mut fill = layer.regions[region].fill_surfaces.clone();
        let mut zones = [(InternalSolid, into_solid), (Internal, into_sparse), (Top, into_solid)]
            .map(|(kind, parameters)| Zone { expolygons: union_ex(&fill.take_type(kind)), parameters });

        let bridges = fill.take_type(BottomBridge);
        let custom_angle = orca_geometry::deg2rad(config.bridge_angle);
        let bridges = if config.bridge_angle > 0. && !config.relative_bridge_angle {
            let angle = custom_angle + self.model_rotation(&self.regions.all[region]);
            expand(bridges, BottomBridge, &mut zones, closing, angle)
        } else {
            // What the other regions of the layer have support for can carry a bridge too.
            let mut other_anchors = vec![];
            if let Some(lower) = layer_index.checked_sub(1).filter(|_| !bridges.is_empty()) {
                for (_, other) in layer.regions.iter().enumerate().filter(|(i, _)| *i != region) {
                    other_anchors.extend(intersection(&other.slices.surfaces, &self.layers[lower].lslices));
                }
            }
            let mut bridges = expand_bridges(bridges, &mut zones, closing, &other_anchors, scale);
            if config.bridge_angle > 0. {
                for bridge in bridges.iter_mut().filter(|b| b.bridge_angle >= 0.) {
                    bridge.bridge_angle += custom_angle;
                }
            }
            bridges
        };
        let [solid, sparse, top] = zones;
        let mut zones = [solid, sparse];
        let bottoms = expand(fill.take_type(Bottom), Bottom, &mut zones, closing, -1.);
        let tops = expand(top.expolygons, Top, &mut zones, closing, -1.);
        let [mut solid, mut sparse] = zones.map(|z| z.expolygons);

        if !print.config.spiral_mode && config.sparse_infill_density > 0. {
            let min_area = scale.scale(scale.scale(config.minimum_sparse_infill_area));
            let small: Vec<_> = sparse.extract_if(.., |e| e.area() <= min_area).collect();
            if !small.is_empty() {
                solid = union_ex_pair(&solid, &small);
            }
        }
        let mut out = SurfaceCollection::default();
        out.append(solid, InternalSolid);
        out.append(sparse, Internal);
        out.surfaces.extend(bridges);
        out.surfaces.extend(bottoms);
        out.surfaces.extend(tops);
        Ok(out)
    }
}
