//! `Print::process`: all steps from the model to the paths, and what surrounds the objects on the plate.
use crate::exporter::fail;
use crate::material;
use crate::tools::{self, LayerTools, ToolOrdering, by_object};
use crate::tower_plan::{self, Tower};
use orca_brim as brim;
use orca_config::enums::{self, DraftShield, SkirtType};
use orca_config::static_config::PrintConfig;
use orca_geometry::{PrintOrder as Order, *};
use orca_slicer::print::{LayerRegion, Print, PrintObject, PrintSettings, Result};
use orca_supports::{Annotations, Need};
use orca_toolpath::{ExtrusionEntity, ExtrusionLoop, ExtrusionPath, ExtrusionRole, Flow, FlowRole};
use std::collections::BTreeMap;

/// OrcaSlicer records elapsed whole seconds by subtracting two UTC
/// timestamps (Utils::get_current_time_utc), including for --mstpp.
pub struct StageTimer(u64);

impl StageTimer {
    pub fn start() -> Self {
        Self(std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs())
    }

    pub fn elapsed(self) -> u64 {
        Self::start().0.wrapping_sub(self.0)
    }
}

/// An object and one of its instances.
pub type Instance = (usize, usize);

/// Instances whose skirts would meet, so that they share one.
#[derive(Clone, Debug, Default)]
pub struct SkirtBrimGroup {
    pub skirt: Vec<ExtrusionLoop>,
    pub instances: Vec<Instance>,
    pub brims: Vec<GroupBrim>,
}
#[derive(Clone, Debug)]
pub struct GroupBrim {
    pub paths: Vec<ExtrusionEntity>,
    pub instances: Vec<Instance>,
    pub filament: usize,
}

/// What `Print` knows about the plate as a whole once everything is sliced.
#[derive(Default)]
pub struct Plate {
    /// Print::process counts only the skirt and brim stage toward the
    /// estimated time with cached geometry.
    pub skirt_brim_seconds: u64,
    /// Warnings about objects that should have supports.
    pub needs_support: Vec<String>,
    /// Warnings about objects with empty layers in between.
    pub empty_layers: Vec<String>,
    /// By layer; every object has its own order when they print one after another.
    pub tools: ToolOrdering,
    /// The order of each object, if it is known because filaments may move between nozzles.
    pub(crate) orders: BTreeMap<usize, ToolOrdering>,
    pub instances: Vec<Instance>,
    pub tower: Option<Tower>,
    pub(crate) belt_wiping: Vec<orca_slicer::print::tool_ordering::WipingExtrusions>,
    pub skirts: Vec<SkirtBrimGroup>,
    pub first_layer_hull: Polygon,
    /// The outlines of the first layer of each object with its brim, relative to the plate.
    pub first_layer_boxes: Vec<BoundingBox>,
    /// The brim of each object, for the area that sticks to the bed.
    pub brims: BTreeMap<usize, Vec<ExtrusionEntity>>,
    /// The number of each region of each object among all distinct regions of the plate.
    pub region_ids: Vec<Vec<usize>>,
    /// Where the numbers begin: an object and its region.
    pub regions: Vec<(usize, usize)>,
    /// The filaments that the settings of the print name. Printing by layer it is what really prints.
    pub filaments: Vec<usize>,
    pub used_filaments: Vec<usize>,
    pub first_layer_filaments: Vec<usize>,
    /// Those of the first layer of each object in turn, which decide when brims get their outlines.
    pub(crate) brim_filaments: Vec<usize>,
    /// What prints instead of mixed filaments on the first layer of each object.
    first_resolution: BTreeMap<usize, BTreeMap<u32, u32>>,
}

pub(crate) fn has_extrusions(region: &LayerRegion) -> bool {
    !region.perimeters.entities.is_empty() || !region.fills.entities.is_empty()
}
pub(crate) fn has_infinite_skirt(c: &PrintConfig) -> bool {
    c.draft_shield == DraftShield::Enabled && c.skirt_loops > 0
}
pub(crate) fn has_skirt(c: &PrintConfig) -> bool {
    c.skirt_height > 0
}
fn arc(scale: Scale, tolerance: f64) -> Join {
    Join::new(JoinType::Round, scale.scale(tolerance))
}

/// Numbers the regions of all objects. Only objects that come from the same one in the model share theirs: upstream
/// means to merge equal regions of different objects too, but never fills the set in which it looks for them.
fn number_regions(print: &Print) -> (Vec<Vec<usize>>, Vec<(usize, usize)>) {
    let mut ids: Vec<Vec<usize>> = vec![];
    let mut regions = vec![];
    for (o, object) in print.objects.iter().enumerate() {
        if o > 0 && print.objects[o - 1].model.id == object.model.id {
            ids.push(ids[o - 1].clone());
            continue;
        }
        let first = regions.len();
        regions.extend((0..object.regions.all.len()).map(|r| (o, r)));
        ids.push((first..regions.len()).collect());
    }
    (ids, regions)
}

pub(crate) fn skirt_flow(print: &Print) -> Result<Flow> {
    let c = &print.settings.config;
    let object = &print.objects[0].config;
    let mut width = c.initial_layer_line_width;
    if width.value <= 0. {
        width = object.line_width;
    }
    let nozzle = nozzle(&print.settings, object.support_filament);
    Ok(Flow::new_from_config_width(FlowRole::Perimeter, width, nozzle, c.initial_layer_print_height as f32)?)
}
pub(crate) fn brim_flow(print: &Print) -> Result<Flow> {
    let c = &print.settings.config;
    let object = &print.objects[0];
    let region = &object.regions.all[0].config;
    let mut width = c.initial_layer_line_width;
    if width.value <= 0. {
        width = region.inner_wall_line_width;
    }
    if width.value <= 0. {
        width = object.config.line_width;
    }
    let nozzle = nozzle(&print.settings, region.outer_wall_filament_id);
    Ok(Flow::new_from_config_width(FlowRole::Perimeter, width, nozzle, c.initial_layer_print_height as f32)?)
}
pub(crate) fn nozzle(settings: &PrintSettings, filament: i32) -> f32 {
    let c = &settings.config;
    c.nozzle_diameter_for_filament(filament, settings.is_bbl_printer).unwrap_or(c.nozzle_diameter[0]) as f32
}

/// The contours of the first layer of all objects and their support.
fn first_layer_islands(print: &Print) -> Result<Vec<Polygon>> {
    let scale = print.settings.scale;
    let mut islands = vec![];
    for o in &print.objects {
        let mut own: Vec<Polygon> = o.layers[0].lslices.iter().map(|e| e.contour.clone()).collect();
        if let Some(support) = o.support_layers.first() {
            if let Some(tree) = &support.tree {
                own.extend(tree.lslices.iter().map(|e| e.contour.clone()));
            } else {
                for e in &support.fills.entities {
                    own.extend(e.covered(true, scale.scaled_epsilon() as f32, scale)?);
                }
            }
        }
        for instance in &o.instances {
            for polygon in &own {
                let mut polygon = polygon.clone();
                polygon.translate(instance.shift);
                islands.push(polygon);
            }
        }
    }
    Ok(islands)
}

/// Runs all steps that need no G-code. `seed` starts the random numbers of fuzzy skin.
pub fn process(print: &mut Print, seed: u32) -> Result<Plate> {
    if print.objects.is_empty() {
        return Err(fail("No object can be printed. It may be too small."));
    }
    if let Some(issue) = print.validate().error {
        return Err(fail(issue.message));
    }
    process_valid(print, seed)
}

fn support_warning(o: &PrintObject, need: Need) -> String {
    let what = match need {
        Need::FloatingRegions => "floating regions",
        Need::Cantilever => "a floating cantilever",
    };
    let name = &o.model.name;
    format!("It seems object {name} has {what}. Please re-orient the object or enable support generation.")
}

/// `process` for a print that the caller has validated.
pub fn process_valid(print: &mut Print, seed: u32) -> Result<Plate> {
    process_valid_with_progress(print, seed, |_, _| {})
}

/// Report the same milestones as Print and PrintObject to interactive callers.
pub fn process_valid_with_progress(
    print: &mut Print,
    seed: impl Into<Option<u32>>,
    progress: impl FnMut(u32, &str),
) -> Result<Plate> {
    process_with_cache(print, seed, progress, &[])
}

/// Resume Print::process with the objects restored by Print::load_cached_data.
/// The cache does not store shared duplicates or plate-level tool ordering.
pub fn process_with_cache(
    print: &mut Print,
    seed: impl Into<Option<u32>>,
    mut progress: impl FnMut(u32, &str),
    loaded: &[bool],
) -> Result<Plate> {
    try_process_with_cache(
        print,
        seed,
        |p, text| {
            progress(p, text);
            Ok(())
        },
        loaded,
    )
}

/// Stop before the next stage if an interactive caller cancels the print.
pub fn try_process_with_cache(
    print: &mut Print,
    seed: impl Into<Option<u32>>,
    mut progress: impl FnMut(u32, &str) -> Result<()>,
    loaded: &[bool],
) -> Result<Plate> {
    let seed = seed.into();
    let cached = |i: usize| loaded.get(i).copied().unwrap_or(false);
    let needs_slicing = |(i, o): &(usize, &mut PrintObject)| o.shared.is_none() && !cached(*i);
    // Print::process dispatches only with an installed pipeline hook. The
    // standalone CLI has no PluginManager. Preserve names for G-code metadata.
    // The GUI validates capabilities before handing off its private snapshot.
    print.find_shared_objects();
    for (i, object) in print.objects.iter_mut().enumerate() {
        if cached(i) {
            object.shared = None;
        }
    }

    let settings = &print.settings;
    for (_, o) in print.objects.iter_mut().enumerate().filter(needs_slicing) {
        progress(5, "Slicing mesh")?;
        o.slice(settings)?;
    }
    for (_, o) in print.objects.iter_mut().enumerate().filter(needs_slicing) {
        progress(15, "Generating walls")?;
        o.make_perimeters(settings, seed)?;
    }
    print.estimate_uncached_curled_extrusions(loaded)?;
    let settings = &print.settings;
    for (_, o) in print.objects.iter_mut().enumerate().filter(needs_slicing) {
        progress(25, "Generating infill regions")?;
        let data = o.prepare_infill(settings)?;
        progress(35, "Generating infill toolpath")?;
        o.infill(settings, &data)?;
    }
    for (_, o) in print.objects.iter_mut().enumerate().filter(needs_slicing) {
        o.ironing(settings)?;
        if o.need_z_contouring() {
            progress(40, "Z contouring")?;
            o.contour_z(settings.scale);
        }
    }
    let contours = orca_supports::contour_layers(settings, &print.objects);
    let mut needs = vec![];
    for (_, o) in print.objects.iter_mut().enumerate().filter(needs_slicing) {
        if !o.has_support() && !settings.no_check {
            progress(50, "Checking support necessity")?;
            needs.extend(orca_supports::support_need(settings, o).map(|need| support_warning(o, need)));
        }
        if o.has_support_material() {
            progress(50, "Generating support")?;
            let annotations = Annotations::from_object(o, settings.scale);
            use enums::{SupportMaterialStyle, SupportType};
            let tree = matches!(o.config.support_type, SupportType::Tree | SupportType::TreeAuto);
            let organic = tree
                && matches!(o.config.support_style, SupportMaterialStyle::Default | SupportMaterialStyle::TreeOrganic);
            let dz = o.belt_global_z;
            // The normal generator starts at zero. Tree supports read the global layers,
            // except for organic supports which build an independent height grid.
            let shift = |o: &mut PrintObject, amount: f64| {
                for l in o.layers.iter_mut() {
                    l.print_z += amount;
                }
                o.slicing.belt_floor_z_shift += amount;
            };
            let local = !tree && dz.abs() > EPSILON;
            if local {
                shift(o, -dz);
            }
            let supports = orca_supports::generate_with_contours(settings, o, &annotations, contours);
            if local {
                shift(o, dz);
            }
            o.support_layers = supports?.into();
            if local || organic && dz.abs() > EPSILON {
                for l in o.support_layers.iter_mut() {
                    l.print_z += dz;
                }
            }
        }
        progress(71, "Detect overhangs for auto-lift")?;
        o.detect_overhangs_for_lift(settings);
    }

    print.share_layers();
    if print.settings.config.belt_printer {
        for i in 0..print.objects.len() {
            crate::belt_brim::generate(print, i)?;
        }
    }
    let mut plate = Plate { needs_support: needs, ..Plate::default() };
    if print.settings.has_wipe_tower() {
        let kind = orca_wipetower::resolve_type(&print.settings.full_config);
        plate.tools = tools::of_print(print, kind == enums::WipeTowerType::Type2)?;
        print.settings.assign_nozzles(plate.tools.groups.clone().unwrap_or_default())?;
        plate.tower = tower_plan::make(print, &mut plate.tools, kind)?;
    } else if !by_object(&print.settings.config) {
        let prism = tower_plan::align_belt(print);
        plate.tools = tools::of_print(print, false)?;
        print.settings.assign_nozzles(plate.tools.groups.clone().unwrap_or_default())?;
        if let Some(prism) = prism {
            plate.belt_wiping = tower_plan::belt_purge(print, &plate.tools, prism);
        }
        if plate.tools.last.is_none() {
            return Err(fail("The print is empty. The model is not printable with current print settings."));
        }
    }
    crate::run::layers_of_all(print, &mut plate.empty_layers)?;
    (plate.region_ids, plate.regions) = number_regions(print);
    let all: Vec<Instance> =
        print.objects.iter().enumerate().flat_map(|(i, o)| (0..o.instances.len()).map(move |j| (i, j))).collect();
    if by_object(&print.settings.config) {
        plate.instances = print.copies_in_turn();
        let layers = tools::before_objects(print, &plate.instances);
        plate.used_filaments = layers.iter().flatten().flatten().copied().collect();
        plate.first_layer_filaments = layers.iter().filter_map(|o| o.first()).flatten().copied().collect();
        plate.orders = tools::assign_by_object(print, &layers, &plate.instances)?;
        let bottom = lowest_print_z(print);
        let mut last = None;
        for &(o, _) in &plate.instances {
            let order = plate.order_of(print, o, last)?;
            plate.first_resolution.extend(order.layers.first().map(|l| (o, l.resolution.clone())));
            last = order.first.map(|f| f as usize);
            if last.is_some() {
                plate.brim_filaments.extend(tools::filaments(&nearest(&order, bottom).extruders));
            }
        }
        for list in [&mut plate.used_filaments, &mut plate.first_layer_filaments] {
            list.sort_unstable();
            list.dedup();
        }
        plate.filaments = tools::filaments(&print.filaments(false));
    } else {
        let resolution = &plate.tools.layers[0].resolution;
        plate.first_resolution = (0..print.objects.len()).map(|o| (o, resolution.clone())).collect();
        plate.used_filaments = tools::filaments(&plate.tools.all);
        plate.filaments = plate.used_filaments.clone();
        // With priming the first one comes last.
        plate.filaments.sort_unstable();
        plate.first_layer_filaments = tools::filaments(&plate.tools.layers[0].extruders);
        plate.brim_filaments = tools::filaments(&nearest(&plate.tools, lowest_print_z(print)).extruders);
        plate.instances = chain(print, &all, Order::Default);
    }
    // The export asks for its own order. The brim goes by the shortest path whatever the setting is.
    progress(70, "Generating skirt & brim")?;
    let skirt_brim = StageTimer::start();
    plate.make_skirt_and_brim(print)?;
    plate.skirt_brim_seconds = skirt_brim.elapsed();
    if !by_object(&print.settings.config) {
        plate.instances = match print.settings.config.print_order {
            enums::PrintOrder::Default => plate.instances,
            enums::PrintOrder::Snake => chain(print, &all, Order::Snake),
            enums::PrintOrder::BestOfStrategies => chain(print, &all, Order::BestOfStrategies),
            enums::PrintOrder::AsObjectList => in_model_order(print, all),
        };
    }
    // Changing layers that others still hold would copy them.
    for o in print.objects.iter_mut().filter(|o| o.shared.is_some()) {
        o.layers = vec![].into();
        o.support_layers = vec![].into();
    }
    let settings = &print.settings;
    for (_, o) in print.objects.iter_mut().enumerate().filter(needs_slicing) {
        progress(75, "Optimizing toolpath")?;
        o.simplify_extrusions(settings);
    }
    print.share_layers();
    if print.settings.config.belt_printer {
        for i in 0..print.objects.len() {
            crate::belt_brim::generate(print, i)?;
        }
    }
    Ok(plate)
}

/// Where the first layer to print is.
fn lowest_print_z(print: &Print) -> f64 {
    let layers = print.objects.iter().flat_map(|o| {
        let support = o.support_layers.first().map(|l| l.print_z);
        o.layers.first().map(|l| l.print_z).into_iter().chain(support)
    });
    layers.fold(f64::MAX, f64::min)
}
/// The layer that is closest to a height, also when none is at it.
fn nearest(order: &ToolOrdering, z: f64) -> &LayerTools {
    let first = order.layers.partition_point(|l| l.print_z < z - EPSILON).min(order.layers.len() - 1);
    let distance = |l: &LayerTools| (l.print_z - z).abs();
    let closer = order.layers[first..].windows(2).take_while(|w| distance(&w[1]) < distance(&w[0]));
    &order.layers[first + closer.count()]
}

fn chain(print: &Print, instances: &[Instance], order: Order) -> Vec<Instance> {
    let points: Vec<_> = instances.iter().map(|&(o, i)| print.objects[o].instances[i].shift).collect();
    let path = order_points_with_strategy(&points, order, None, print.settings.scale);
    path.into_iter().map(|i| instances[i]).collect()
}
fn in_model_order(print: &Print, mut instances: Vec<Instance>) -> Vec<Instance> {
    let place = |&(o, i): &Instance| {
        let object = &print.objects[o];
        let model = print.model.objects.iter().position(|m| m.id == object.model.id);
        (model, object.instances[i].instance)
    };
    instances.sort_by_key(place);
    instances
}

/// Sets that grow together, as in upstream's loops over `parent`.
struct Union(Vec<usize>);
impl Union {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }
    fn root(&self, mut i: usize) -> usize {
        while self.0[i] != i {
            i = self.0[i];
        }
        i
    }
    /// The set of `a` takes the one of `b` in.
    fn unite(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.root(a), self.root(b));
        self.0[b] = a;
        a != b
    }
    fn groups(&self) -> BTreeMap<usize, Vec<usize>> {
        let mut out = BTreeMap::<usize, Vec<usize>>::new();
        for i in 0..self.0.len() {
            out.entry(self.root(i)).or_default().push(i);
        }
        out
    }
}

struct Item {
    points: Vec<Point>,
    /// The prime tower has none, and gets no skirt on its own.
    instance: Option<Instance>,
}

impl Plate {
    /// The order of an object that prints after another one, which ended with the filament `last`.
    pub(crate) fn order_of(&self, print: &Print, object: usize, last: Option<usize>) -> Result<ToolOrdering> {
        self.orders.get(&object).cloned().map_or_else(|| tools::of_object(print, object, last), Ok)
    }
    fn make_skirt_and_brim(&mut self, print: &Print) -> Result<()> {
        let c = &print.settings.config;
        let scale = print.settings.scale;
        let mut hull = vec![];
        let mut brim = brim::Brim::default();
        if !c.belt_printer && print.has_brim() {
            brim = self.make_brim(print)?;
            for polygon in &mut brim.islands {
                polygon.douglas_peucker(scale.scale(RESOLUTION));
            }
            let mut islands = first_layer_islands(print)?;
            islands.append(&mut brim.islands);
            hull.extend(union(&islands).into_iter().flat_map(|p| p.points));
        }
        for (i, o) in print.objects.iter().enumerate() {
            let mut bounds = match brim.bounds.get(i) {
                Some(b) if o.has_brim() && b.defined => *b,
                _ => first_layer_box(print, o),
            };
            // All apron bands contribute to the object box. Bed levelling and
            // priming use only the lowest band preceding the object.
            if c.belt_printer {
                let origin = Point::new_scale(scale, print.settings.origin[0], print.settings.origin[1]);
                for (j, l) in o.belt_prologue.iter().chain(o.layers.iter()).enumerate() {
                    for e in &l.belt_brim {
                        let ExtrusionEntity::Path(path) = e else { continue };
                        let width = scale.scaled(path.width.into()) as f32;
                        let area =
                            offset_lines(&path.polyline.to_polyline(), 0.5 * width, Join::SQUARE, EndType::Butt, 0.);
                        let mut bb = area.extents();
                        bb.translate(o.instances[0].shift - origin);
                        bounds.merge_box(bb);
                        if j == 0 && !o.belt_prologue.is_empty() {
                            for inst in &o.instances {
                                hull.extend(area.iter().flat_map(|p| p.points.iter().map(|&pt| pt + inst.shift)));
                            }
                        }
                    }
                }
            }
            self.first_layer_boxes.push(bounds);
        }
        if !c.belt_printer && (has_skirt(c) || has_infinite_skirt(c) || print.has_brim()) {
            let shared = self.make_skirt(print, &brim, &mut hull)?;
            if by_object(c) && c.skirt_type == SkirtType::PerObject && shared {
                return Err(fail(
                    "Per-object skirts cannot fit between the objects in By object print sequence.\n\n\
                     Move the objects farther apart, reduce brim/skirt size, switch Skirt type to Combined, \
                     or switch Print sequence to By layer.",
                ));
            }
        }
        if hull.is_empty() {
            hull.extend(first_layer_islands(print)?.into_iter().flat_map(|p| p.points));
        }
        hull.extend(self.tower_corners(print));
        self.first_layer_hull = convex_hull(hull);
        self.brims = brim.by_object;
        Ok(())
    }

    /// `Print::first_layer_wipe_tower_corners`
    pub(crate) fn tower_corners(&self, print: &Print) -> Vec<Point> {
        let Some(Tower { data, kind, .. }) = self.tower.as_ref().filter(|t| !t.data.layers.is_empty()) else {
            return vec![];
        };
        let settings = &print.settings;
        let c = &settings.config;
        let [min, max] = data.bounds;
        let (width, depth) = (max[0] - min[0], max[1] - min[1]);
        let [x, y] = [0, 1].map(|i| min[i] + f64::from(data.rib_offset[i]));
        let mut points = vec![[x, y], [x + width, y], [x + width, y + depth], [x, y + depth]];
        let center = [0, 1].map(|i| (points[0][i] + points[2][i]) / 2.);
        let cone = *kind == enums::WipeTowerType::Type2 && c.wipe_tower_wall_type == enums::WipeTowerWallType::Cone;
        let angle = if cone { c.wipe_tower_cone_angle } else { 0. };
        let (radius, flatness) =
            orca_wipetower::cone_base(c.prime_tower_width, data.height.into(), data.depth.into(), angle);
        let radius = radius + f64::from(data.brim);
        let mut alpha = 0f64;
        while alpha < 2. * std::f64::consts::PI {
            points.push([center[0] + radius * (alpha.cos() / flatness), center[1] + radius * alpha.sin()]);
            alpha += std::f64::consts::PI / 20.;
        }
        let (angle, place) = tower_plan::place(settings);
        let (sin, cos) = angle.sin_cos();
        let shift = [0, 1].map(|i| place[i] + settings.origin[i]);
        let scaled = |v: f64| settings.scale.scale(v).round() as Coord;
        let place =
            |[x, y]: [f64; 2]| Point::new(scaled(cos * x - sin * y + shift[0]), scaled(sin * x + cos * y + shift[1]));
        points.into_iter().map(place).collect()
    }

    /// Where the first layer of the tower leaves no room for a brim. Only the first type of tower tells.
    fn tower_outline(&self, print: &Print) -> Vec<ExPolygon> {
        let Some(tower) = self.tower.as_ref().filter(|t| t.kind == enums::WipeTowerType::Type1) else {
            return vec![];
        };
        let (_, place) = tower_plan::place(&print.settings);
        let rib = tower.data.rib_offset;
        let scaled = |i: usize| print.settings.scale.scale(f64::from(place[i] as f32 + rib[i])).round() as Coord;
        let shift = Point::new(scaled(0), scaled(1));
        let walls = tower.data.walls.first().map_or(&[][..], |w| &w.1);
        let outline = |wall: &Vec<Point>| {
            let mut points = wall.clone();
            points.dedup();
            let mut outline = ExPolygon { contour: Polygon::new(points), holes: vec![] };
            outline.translate(shift);
            outline
        };
        walls.iter().map(outline).collect()
    }

    /// Brim.cpp and ExclusionVolumeGeometry.cpp: resolve the first wall's
    /// physical nozzles at layer zero. Unknown assignments need every obstacle.
    fn brim_exclusions(&self, print: &Print) -> Vec<Vec<orca_config::bed::BedExcludeRegion>> {
        let settings = &print.settings;
        if !settings.full_config.has_bed_exclude_volumes() {
            return vec![vec![]; print.objects.len()];
        }
        let c = &settings.config;
        let exclusions = settings.full_config.get_bed_excluded_regions_by_extruder();
        (0..print.objects.len())
            .map(|i| {
                let owner = self.first_wall_filament(print, i).saturating_sub(1) as u32;
                let ids = orca_config::mixer::expand_mixed_filaments(
                    &[owner],
                    &c.filament_is_mixed,
                    &c.filament_mixed_components,
                );
                let heads: Option<Vec<_>> = ids
                    .into_iter()
                    .map(|id| {
                        let f = id as usize;
                        settings
                            .nozzle_groups
                            .as_ref()
                            .and_then(|g| {
                                let map = if g.moves { g.layers.first()? } else { &g.map };
                                g.nozzles.get(*map.get(f)?).map(|n| n.extruder)
                            })
                            .or_else(|| {
                                orca_config::bed::bed_exclusion_extruder_for_filament(
                                    f,
                                    &c.filament_map,
                                    c.filament_map_mode,
                                    settings.is_bbl_printer,
                                    settings.nozzle_groups.is_some(),
                                    exclusions.len(),
                                )
                            })
                    })
                    .collect();
                exclusions
                    .iter()
                    .enumerate()
                    .filter(|(e, _)| heads.as_ref().is_none_or(|h| h.is_empty() || h.contains(e)))
                    .flat_map(|(_, rs)| rs.iter().cloned())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn make_brim(&self, print: &Print) -> Result<brim::Brim> {
        let settings = &print.settings;
        let (c, scale) = (&settings.config, settings.scale);
        let origin = Point::new_scale(scale, settings.origin[0], settings.origin[1]);
        let speeds = material::SpeedTable::new(&settings.full_config);
        let beds = material::beds(settings);
        let mut covered = vec![];
        for o in &print.objects {
            let mut own = vec![];
            if let Some(support) = o.support_layers.first() {
                for e in &support.fills.entities {
                    own.extend(e.covered(true, 0., scale)?);
                }
            }
            covered.push(own);
        }
        let shifts: Vec<Vec<_>> =
            print.objects.iter().map(|o| o.instances.iter().map(|i| i.shift - origin).collect()).collect();
        let regions: Vec<Vec<Vec<ExPolygon>>> = print
            .objects
            .iter()
            .map(|o| {
                let expolygons = |r: &LayerRegion| r.slices.surfaces.iter().map(|s| s.expolygon.clone()).collect();
                o.layers[0].regions.iter().map(expolygons).collect()
            })
            .collect();
        let per_object = self.brim_exclusions(print);
        let objects: Vec<_> = print
            .objects
            .iter()
            .enumerate()
            .map(|(i, o)| brim::Object {
                config: &o.config,
                filament: self.first_wall_filament(print, i),
                groups: o
                    .first_layer_groups
                    .iter()
                    .map(|g| brim::Group {
                        slices: &g.slices,
                        height: material::group_height(o, &g.volumes),
                        thermal_length: material::group_thermal_length(settings, o, &g.volumes),
                    })
                    .collect(),
                raw: &o.layers[0].lslices,
                regions: &regions[i],
                shifts: &shifts[i],
                support: brim::Support {
                    fills: &covered[i],
                    tree: o.support_layers.first().and_then(|l| l.tree.as_ref()).map(|t| t.lslices.as_slice()),
                    enabled: o.has_support_material(),
                },
                ears: &o.model.brim_points,
                transform: o.model.instances[0].transform,
                center: o.center_offset,
                adhesion: material::adhesion(settings, o),
                max_speed: speeds.max_for(&o.model.config),
                beds: &beds,
                exclusions: &per_object[i],
            })
            .collect();
        let plate = brim::Plate {
            objects: &objects,
            extruders: &self.brim_filaments,
            by_object: by_object(c),
            combine: c.combine_brims,
            flow: brim_flow(print)?,
            first_height: c.initial_layer_print_height,
            scale,
            shift: origin,
            tower: &self.tower_outline(print),
        };
        Ok(brim::make_brim(&plate)?)
    }

    /// The filament of the outer walls on the first layer, counted from 1.
    fn first_wall_filament(&self, print: &Print, object: usize) -> usize {
        let o = &print.objects[object];
        let regions = o.layers[0].regions.iter().zip(&o.regions.all).filter(|(r, _)| has_extrusions(r));
        let filaments = regions.map(|(_, r)| r.config.outer_wall_filament_id as usize);
        let first = filaments.fold(print.settings.config.filament_diameter.len(), usize::min);
        let resolved = self.first_resolution.get(&object).and_then(|r| r.get(&(first as u32).checked_sub(1)?));
        resolved.map_or(first, |f| *f as usize + 1)
    }

    /// Returns whether objects that should have had skirts of their own share one.
    fn make_skirt(&mut self, print: &Print, brim: &brim::Brim, hull: &mut Vec<Point>) -> Result<bool> {
        let c = &print.settings.config;
        let scale = print.settings.scale;
        let round = arc(scale, 0.1);
        let infinite = has_infinite_skirt(c);
        let generate = has_skirt(c) || infinite;
        let height = |o: &PrintObject| {
            let layers = if infinite { o.layers.len() } else { o.layers.len().min(c.skirt_height as usize) };
            o.layers[layers - 1].print_z
        };
        let top = if generate { print.objects.iter().map(height).fold(0., f64::max) } else { f64::INFINITY };
        let flow = skirt_flow(print)?;
        let extruded = f64::from(flow.spacing) * f64::from(c.skirt_loops);
        let grouping = scale.scaled(c.skirt_distance + extruded) as f32;

        let mut items = vec![];
        for (o, object) in print.objects.iter().enumerate() {
            let mut points = vec![];
            for layer in object.layers.iter().take_while(|l| l.print_z <= top) {
                points.extend(layer.lslices.iter().flat_map(|e| &e.contour.points));
            }
            for layer in object.support_layers.iter().take_while(|l| l.print_z <= top) {
                layer.fills.entities.iter().for_each(|e| e.collect_points(&mut points));
            }
            let outline = convex_hull(points).points;
            if outline.len() < 3 {
                continue;
            }
            for (i, instance) in object.instances.iter().enumerate() {
                let mut points: Vec<_> = outline.iter().map(|p| *p + instance.shift).collect();
                let areas = brim.areas.get(&(o, i)).into_iter().flatten();
                points.extend(areas.flat_map(|e| &e.contour.points));
                items.push(Item { points, instance: Some((o, i)) });
            }
        }
        let tower = self.tower_corners(print);
        if tower.len() >= 3 {
            items.push(Item { points: tower, instance: None });
        }
        let mut sets = Union::new(items.len());
        let points = |group: &[usize]| group.iter().flat_map(|i| items[*i].points.iter().copied()).collect::<Vec<_>>();
        if c.skirt_type == SkirtType::Combined {
            for i in 1..items.len() {
                sets.unite(0, i);
            }
        } else {
            let mut changed = true;
            while changed {
                changed = false;
                let envelopes: Vec<_> = sets
                    .groups()
                    .into_iter()
                    .filter_map(|(root, group)| {
                        let hull = convex_hull(points(&group));
                        if group.iter().all(|i| items[*i].instance.is_none()) {
                            return Some((root, hull));
                        }
                        Some((root, offset_polygon(&hull, grouping, round).into_iter().next()?))
                    })
                    .collect();
                for (i, a) in envelopes.iter().enumerate() {
                    for b in &envelopes[i + 1..] {
                        if sets.root(a.0) != sets.root(b.0) && !intersection(&a.1, &b.1).is_empty() {
                            changed |= sets.unite(a.0, b.0);
                        }
                    }
                }
            }
        }
        let mut shared = false;
        for group in sets.groups().into_values() {
            let instances: Vec<_> = group.iter().filter_map(|i| items[*i].instance).collect();
            if instances.is_empty() {
                continue;
            }
            let mut skirt = vec![];
            if generate {
                shared |= c.skirt_type == SkirtType::PerObject && instances.len() > 1;
                skirt = self.skirt_loops(print, &convex_hull(points(&group)), flow, hull)?;
                skirt.reverse();
            }
            let brims = self.group_brims(print, brim, &instances)?;
            if !skirt.is_empty() || !brims.is_empty() {
                self.skirts.push(SkirtBrimGroup { skirt, instances, brims });
            }
        }
        Ok(shared)
    }

    /// Loops around an outline, from the inside, until every filament has extruded enough.
    fn skirt_loops(
        &self,
        print: &Print,
        around: &Polygon,
        flow: Flow,
        hull: &mut Vec<Point>,
    ) -> Result<Vec<ExtrusionLoop>> {
        let c = &print.settings.config;
        let scale = print.settings.scale;
        let volume = flow.mm3_per_mm()?;
        let filaments: Vec<_> = print.filaments(false).into_iter().map(|f| f as usize).collect();
        let tools = orca_gcode::Extruders::new(c.clone(), filaments.iter().max().map_or(0, |f| f + 1));
        let step = scale.scale(f64::from(flow.spacing)) as f32;
        let mut distance = scale.scale(c.skirt_distance - f64::from(flow.spacing / 2.)) as f32;
        let mut length = vec![0.; filaments.len()];
        let mut current = 0;
        let mut loops = vec![];
        let mut left = c.skirt_loops;
        while left > 0 {
            distance += step;
            let mut rings = offset_polygon(around, distance, arc(scale, 0.1));
            rings.iter_mut().for_each(|p| p.douglas_peucker(scale.scale(0.05)));
            let Some(ring) = union(&rings).into_iter().next() else { break };
            let closed = Polyline::new(ring.points.iter().chain(ring.points.first()).copied().collect());
            let height = c.initial_layer_print_height as f32;
            let line = Polyline3::from_polyline(&closed, 0);
            let path = ExtrusionPath::new(line, ExtrusionRole::Skirt, f64::from(volume as f32), flow.width, height);
            loops.push(ExtrusionLoop { loop_role: ExtrusionLoop::SKIRT, paths: vec![path], ..Default::default() });
            if c.min_skirt_length > 0. {
                length[current] += scale.unscaled(1) * ring.length() * tools.e_per_mm(filaments[current], volume);
                if length[current] < c.min_skirt_length {
                    // The last loop repeats until it is long enough.
                    left += i32::from(left == 1);
                } else if current + 1 < filaments.len() {
                    current += 1;
                }
            }
            left -= 1;
        }
        let outside = offset_polygon(around, distance + 0.5 * step, arc(scale, 0.1));
        hull.extend(outside.into_iter().flat_map(|p| p.points));
        Ok(loops)
    }

    fn group_brims(&self, print: &Print, brim: &brim::Brim, instances: &[Instance]) -> Result<Vec<GroupBrim>> {
        let c = &print.settings.config;
        let scale = print.settings.scale;
        let filament = |i: &Instance| {
            let filament = self.first_wall_filament(print, i.0);
            (filament > 0).then(|| filament - 1)
        };
        let with_brim: Vec<_> =
            instances.iter().filter(|i| brim.by_instance.get(i).is_some_and(|b| !b.is_empty())).copied().collect();
        let own = |i: Instance| {
            let paths = brim.by_instance[&i].clone();
            Some(GroupBrim { paths, instances: vec![i], filament: filament(&i)? })
        };
        if !c.combine_brims || with_brim.len() < 2 {
            return Ok(with_brim.into_iter().filter_map(own).collect());
        }
        let flow = brim_flow(print)?;
        let reach = (flow.scaled_spacing(scale) as f64 * 2.) as Coord as f32;
        let round = arc(scale, RESOLUTION);
        let mut sets = Union::new(with_brim.len());
        for (i, first) in with_brim.iter().enumerate() {
            let grown = offset_ex(&brim.areas[first], reach, round);
            for (j, second) in with_brim.iter().enumerate().skip(i + 1) {
                if !intersection_ex(&grown, &brim.areas[second]).is_empty() {
                    sets.unite(i, j);
                }
            }
        }
        let mut out = vec![];
        for group in sets.groups().into_values() {
            let instances: Vec<_> = group.iter().map(|i| with_brim[*i]).collect();
            let Some(filament) = filament(&instances[0]) else { continue };
            if let &[single] = &instances[..] {
                out.extend(own(single));
                continue;
            }
            let areas: Vec<_> = instances.iter().flat_map(|i| brim.areas[i].iter().cloned()).collect();
            let resolution = scale.scaled(c.resolution) as f32;
            let cleanup = resolution.max(scale.scaled_epsilon() as f32);
            let join = Join::new(JoinType::Round, f64::from(resolution));
            let area = offset2_ex(&union_ex(&areas), cleanup, -cleanup, join);
            if area.is_empty() {
                continue;
            }
            let plate = brim::Plate {
                objects: &[],
                extruders: &[],
                by_object: false,
                combine: true,
                flow,
                first_height: c.initial_layer_print_height,
                scale,
                shift: Point::default(),
                tower: &[],
            };
            out.push(GroupBrim { paths: plate.infill(&area, Point::default())?, instances, filament });
        }
        Ok(out)
    }
}

fn first_layer_box(print: &Print, o: &PrintObject) -> BoundingBox {
    let origin = print.settings.origin;
    let origin = Point::new_scale(print.settings.scale, origin[0], origin[1]);
    let mut layer = BoundingBox::default();
    o.layers[0].lslices_bboxes.iter().for_each(|b| layer.merge_box(*b));
    let mut out = BoundingBox::default();
    for instance in &o.instances {
        let mut own = layer;
        own.translate(instance.shift - origin);
        out.merge_box(own);
    }
    out
}
