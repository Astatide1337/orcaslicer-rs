//! What GCode.cpp keeps from one move to the next.
use crate::layer::LayerState;
use crate::overhang::Estimator;
use crate::parser::Parser;
use crate::plate::Plate;
use crate::tower::TowerState;
use orca_config::enums::{ConfigEnum, ExtruderType};
use orca_config::option::get_at;
use orca_config::placeholder::PlaceholderParser;
use orca_config::static_config::{PrintConfig, PrintObjectConfig, PrintRegionConfig};
use orca_config::variants::get_config_index_base;
use orca_gcode::extents::InternalRegions;
use orca_gcode::{GCodeWriter, SmallAreaInfillFlowCompensator, quantize};
use orca_geometry::{Coord, EPSILON, ExPolygon, MultiPoint, Point, Point3, Polygon, Polyline, Scale};
use orca_seams::placer::Placer;
use orca_seams::travel::Planner;
use orca_slicer::print::grouping::{Nozzle, NozzleGroups};
use orca_slicer::print::{Error, Layer, Print, Result, SupportLayer};
use orca_toolpath::ExtrusionRole;

pub(crate) fn fail(e: impl std::fmt::Display) -> Error {
    Error::Slicing(e.to_string())
}
pub(crate) fn on(v: &[u8], i: usize) -> bool {
    *get_at(v, i) != 0
}

/// The layer that is being printed, of an object or of its support.
#[derive(Clone, Copy)]
pub struct Current<'a> {
    /// An index into `Print::objects`.
    pub object: usize,
    pub layer: Option<&'a Layer>,
    pub support: Option<&'a SupportLayer>,
    pub id: usize,
    pub print_z: f64,
    pub height: f64,
}
impl<'a> Current<'a> {
    pub fn of_object(object: usize, layer: &'a Layer) -> Self {
        Self { object, layer: Some(layer), support: None, id: layer.id, print_z: layer.print_z, height: layer.height }
    }
    pub fn of_support(object: usize, support: &'a SupportLayer) -> Self {
        let SupportLayer { id, print_z, height, .. } = *support;
        Self { object, layer: None, support: Some(support), id, print_z, height }
    }
    /// Lies on the bed.
    pub fn is_first(&self) -> bool {
        self.id == 0 && (self.print_z - self.height).abs() < EPSILON
    }
}

/// Whether travels may plan around walls, and around which.
#[derive(Clone, Copy)]
pub struct Crossing {
    /// Between objects instead of inside of one.
    pub use_external: bool,
    pub external_once: bool,
    pub disabled_once: bool,
}
impl Crossing {
    pub(crate) fn reset_once(&mut self) {
        self.external_once = false;
        self.disabled_once = false;
    }
}

/// Moves back over what was just printed, to clean the nozzle while it retracts.
#[derive(Clone, Debug, Default)]
pub struct Wipe {
    pub enable: bool,
    pub path: Polyline,
}

/// The mean flow of the paths of one loop, which shares one pressure advance value.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MultiFlow {
    pub average: f64,
    pub pa_set: bool,
}

/// The sums that go into the statistics.
#[derive(Clone, Copy, Debug, Default)]
pub struct SeamTotals {
    pub gap: f32,
    pub scarf: f32,
}

/// Which roles have their own fan speed running, and since which layer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RoleFans {
    pub on: [bool; 20],
    pub layer: [i32; 20],
}

pub struct Exporter<'a> {
    pub print: &'a Print,
    pub writer: GCodeWriter,
    /// The settings of what is being printed. The object and region stay after the last one until the next begins.
    pub c: &'a PrintConfig,
    pub o: &'a PrintObjectConfig,
    pub r: &'a PrintRegionConfig,
    pub scale: Scale,
    /// Where the coordinates of the paths begin, in G-code coordinates.
    pub origin: [f64; 2],
    pub last_pos: Point,
    pub(crate) imex: crate::imex::Mode,
    pub last_pos_defined: bool,
    pub(crate) spaces: Vec<crate::exclusion::Space>,
    pub startup: Option<orca_gcode::processor::PositionState>,
    pub current: Option<Current<'a>>,
    pub object_layer_over_raft: bool,
    pub layer_count: u32,
    pub(crate) calibration: Option<(orca_calibration::Mode, &'a orca_calibration::Params)>,
    pub(crate) calibration_speed: Option<f64>,
    pub layer_index: i32,
    pub nominal_z: f64,
    /// The share of a layer that prints now, and its height.
    pub sublayer: Option<(f64, f64)>,
    /// The nozzle still has to move up to the new layer.
    pub need_layer_lift: bool,
    pub wipe: Wipe,
    pub crossing: Crossing,
    pub(crate) planner: Planner<'a>,
    /// The outlines of all objects of the layer, once a travel between objects needs them.
    pub(crate) external: Option<ExternalBoundary>,
    /// Of an object and a layer of it.
    pub(crate) internal_regions: Option<((usize, usize), InternalRegions<'a>)>,
    pub placers: Vec<Placer>,
    pub estimator: Estimator,
    pub small_areas: Option<SmallAreaInfillFlowCompensator>,
    pub loop_clipping: bool,
    pub cooling_markers: bool,
    pub role_markers: bool,
    pub spiral_vase: bool,
    pub(crate) resonance_avoidance: bool,
    pub(crate) multi_flow: MultiFlow,
    pub last_role: ExtrusionRole,
    pub last_tag_role: ExtrusionRole,
    pub(crate) last_role_but_gap_fill: ExtrusionRole,
    pub last_width: f32,
    pub last_height: f32,
    pub(crate) last_mm3_per_mm: f64,
    pub(crate) fans: RoleFans,
    pub seam_totals: SeamTotals,
    pub(crate) first_layer_filaments: std::collections::BTreeSet<usize>,
    /// Hears the number of each layer before it is planned.
    pub(crate) on_layer: Option<&'a dyn Fn(usize)>,
    pub parser: crate::parser::Parser,
    pub(crate) plate: &'a Plate,
    pub(crate) state: LayerState,
    pub(crate) most_used_extruder: usize,
    /// A photo was taken where it spoils a traditional time lapse.
    pub(crate) flawed_photos: bool,
    pub(crate) ooze_prevention: bool,
    nozzles: &'a LayerNozzles,
    /// Which layer's nozzles decide where the settings of filaments are: the number that the object gives the layer.
    column_layer: usize,
    /// The filament that the start G-code left in the nozzle.
    pub(crate) start_filament: Option<usize>,
    pub(crate) toolchange_count: i32,
    /// The prime tower, once the layers begin.
    pub(crate) tower_state: Option<TowerState>,
    pub(crate) filament_use: crate::summary::FilamentUse,
    /// The pressure advance that the last filament began with.
    pub(crate) pa_reset: Option<f64>,
}

/// The outlines of all objects at one height.
pub(crate) struct ExternalBoundary {
    pub print_z: f64,
    pub support: bool,
    pub polygons: Vec<Polygon>,
}

/// The tags that the processor reads back from comments.
#[derive(Clone, Copy)]
pub enum Tag {
    Role,
    WipeStart,
    WipeEnd,
    Height,
    Width,
    LayerChange,
    ColorChange,
    PausePrint,
    CustomGCode,
}
impl Tag {
    pub fn text(self, bbl: bool) -> &'static str {
        let (theirs, ours) = match self {
            Self::Role => (" FEATURE: ", "TYPE:"),
            Self::WipeStart => (" WIPE_START", "WIPE_START"),
            Self::WipeEnd => (" WIPE_END", "WIPE_END"),
            Self::Height => (" LAYER_HEIGHT: ", "HEIGHT:"),
            Self::Width => (" LINE_WIDTH: ", "WIDTH:"),
            Self::LayerChange => (" CHANGE_LAYER", "LAYER_CHANGE"),
            Self::ColorChange => (" COLOR_CHANGE", "COLOR_CHANGE"),
            Self::PausePrint => (" PAUSE_PRINTING", "PAUSE_PRINT"),
            Self::CustomGCode => (" CUSTOM_GCODE", "CUSTOM_GCODE"),
        };
        if bbl { theirs } else { ours }
    }
}

impl<'a> Exporter<'a> {
    pub(crate) fn new(
        print: &'a Print,
        plate: &'a Plate,
        parser: PlaceholderParser,
        nozzles: &'a LayerNozzles,
    ) -> Result<Self> {
        let c = nozzles.config(0);
        let settings = &print.settings;
        let mut writer = GCodeWriter::new(c.clone(), plate.filaments.clone());
        if c.belt_printer {
            writer.kinematics.install_belt(c, false);
            writer.force_normal_lift = true;
            let belt = settings.belt();
            if belt.axis_remap_enabled() {
                writer.kinematics.remap = belt.remap.map(usize::from);
                writer.kinematics.build_volume_max = belt.printable_max;
            }
        }
        let imex = crate::imex::Mode::new(print);
        writer.offset = [0, 1].map(|i| settings.origin[i] + imex.offset[i]);
        writer.full_gcode_comment = c.gcode_comments;
        writer.bbl = settings.is_bbl_printer;
        let compensation = &c.small_area_infill_flow_compensation_model;
        let small_areas =
            settings.default_region_config.small_area_infill_flow_compensation && !compensation.is_empty();
        let small_areas = small_areas.then(|| SmallAreaInfillFlowCompensator::new(compensation));
        Ok(Self {
            print,
            c,
            o: &settings.default_object_config,
            r: &settings.default_region_config,
            scale: settings.scale,
            origin: [0.; 2],
            last_pos: Point::default(),
            imex,
            last_pos_defined: false,
            spaces: crate::exclusion::Space::spaces(settings),
            startup: None,
            current: None,
            object_layer_over_raft: false,
            layer_count: 0,
            calibration: None,
            calibration_speed: None,
            layer_index: -1,
            nominal_z: 0.,
            sublayer: None,
            need_layer_lift: false,
            wipe: Wipe { enable: plate.filaments.iter().any(|f| on(&c.wipe, *f)), ..Default::default() },
            crossing: Crossing { use_external: false, external_once: false, disabled_once: true },
            planner: Planner::idle(settings.scale),
            external: None,
            internal_regions: None,
            placers: print.objects.iter().map(|o| Placer::new(o, settings)).collect::<Result<_>>()?,
            estimator: Estimator::default(),
            small_areas: small_areas.transpose().map_err(fail)?,
            loop_clipping: true,
            cooling_markers: true,
            role_markers: c.max_volumetric_extrusion_rate_slope > 0.,
            spiral_vase: c.spiral_mode,
            resonance_avoidance: true,
            multi_flow: MultiFlow::default(),
            last_role: ExtrusionRole::None,
            last_tag_role: ExtrusionRole::None,
            last_role_but_gap_fill: ExtrusionRole::None,
            last_width: 0.,
            last_height: 0.,
            last_mm3_per_mm: 0.,
            fans: RoleFans { on: [false; 20], layer: [-1; 20] },
            seam_totals: SeamTotals::default(),
            first_layer_filaments: Default::default(),
            on_layer: None,
            parser: Parser::new(parser, plate.filaments.clone()),
            plate,
            state: LayerState { exclude_objects: c.exclude_object, ..Default::default() },
            most_used_extruder: 0,
            flawed_photos: false,
            ooze_prevention: false,
            start_filament: None,
            toolchange_count: 0,
            nozzles,
            column_layer: 0,
            tower_state: None,
            pa_reset: None,
            filament_use: Default::default(),
            writer,
        })
    }
    pub(crate) fn bbl(&self) -> bool {
        self.print.settings.is_bbl_printer
    }
    pub(crate) fn tag(&self, tag: Tag) -> &'static str {
        tag.text(self.bbl())
    }
    pub(crate) fn filament(&self) -> usize {
        self.writer.filament().expect("a filament is selected before anything prints")
    }
    /// The nozzle of the active filament.
    pub(crate) fn tool(&self) -> usize {
        self.writer.filament().map_or(0, |f| self.written_extruder(f))
    }
    /// What the writer takes for the extruder of a filament. The grouping places filaments that nothing uses too, and
    /// `extruder_id` does not follow it there.
    pub(crate) fn written_extruder(&self, filament: usize) -> usize {
        self.c.filament_map.get(filament).map_or(0, |id| (id - 1) as usize)
    }
    /// Whether the active filament is in the extruder that takes the photos.
    pub(crate) fn photographs(&self) -> bool {
        self.writer.filament().map_or(0, |f| self.extruder_id(f)) == self.most_used_extruder
    }
    pub fn extruder_id(&self, filament: usize) -> usize {
        self.print.settings.config.filament_map.get(filament).map_or(0, |id| (id - 1) as usize)
    }
    /// Where the settings of the active filament are in lists with one value for each filament variant.
    pub(crate) fn fi(&self) -> usize {
        self.filament_index(self.filament())
    }
    pub(crate) fn filament_index(&self, filament: usize) -> usize {
        self.nozzles.columns.of(filament, self.column_layer)
    }
    /// The settings of filaments are where the nozzles of this layer have them.
    pub(crate) fn use_columns(&mut self, layer: usize) {
        self.column_layer = layer;
        self.refresh_column();
    }
    /// `Extruder::set_config_index` for the active filament.
    pub(crate) fn refresh_column(&mut self) {
        if let Some(filament) = self.writer.filament().filter(|_| self.nozzles.columns.moves()) {
            let column = self.filament_index(filament);
            self.writer.tools.set_config_index(filament, column as i32);
        }
    }
    /// `update_layer_related_config`: filaments are in the nozzles of this layer from now on.
    pub(crate) fn use_nozzles(&mut self) {
        if self.nozzles.columns.moves() {
            self.c = self.nozzles.config(usize::try_from(self.layer_index).unwrap_or(0));
            let own = &mut self.writer.tools.config;
            own.filament_map.clone_from(&self.c.filament_map);
            own.filament_volume_map.clone_from(&self.c.filament_volume_map);
            own.filament_nozzle_map.clone_from(&self.c.filament_nozzle_map);
        }
    }
    /// Where the settings of the active nozzle are in lists with one value for each nozzle variant.
    pub(crate) fn ni(&self) -> usize {
        self.writer.filament().map_or(0, |f| self.nozzles.nozzle_column(f, self.column_layer))
    }

    pub fn is_first_layer(&self) -> bool {
        self.current.is_some_and(|l| l.is_first())
    }
    pub(crate) fn layer_id(&self) -> i32 {
        self.current.map_or(-1, |l| l.id as i32)
    }

    /// Moves the origin without moving the nozzle.
    pub fn set_origin(&mut self, origin: [f64; 2]) {
        // This one is rounded, unlike other conversions.
        let f = |i: usize| self.scale.scale(self.origin[i] - origin[i]).round() as Coord;
        let shift = Point::new(f(0), f(1));
        self.last_pos += shift;
        self.wipe.path.translate(shift);
        self.origin = origin;
    }
    pub fn set_last_pos(&mut self, p: Point) {
        self.last_pos = p;
        self.last_pos_defined = true;
        self.startup = None;
    }
    pub fn point_to_gcode(&self, p: Point) -> [f64; 2] {
        let offset = get_at(&self.c.extruder_offset, self.tool());
        [self.scale.unscaled(p.x) + self.origin[0] - offset[0], self.scale.unscaled(p.y) + self.origin[1] - offset[1]]
    }
    pub fn gcode_to_point(&self, [x, y]: [f64; 2]) -> Point {
        let offset =
            if self.writer.filament().is_some() { *get_at(&self.c.extruder_offset, self.tool()) } else { [0.; 2] };
        let f = |v: f64| self.scale.scale(v) as Coord;
        Point::new(f(x - self.origin[0] + offset[0]), f(y - self.origin[1] + offset[1]))
    }
    /// As the G-code will show it.
    pub(crate) fn point_to_gcode_quantized(&self, p: Point3) -> [f64; 3] {
        let digits = 3 + usize::from(self.writer.high_precision());
        let [x, y] = self.point_to_gcode(p.xy());
        [quantize(x, digits), quantize(y, digits), quantize(self.scale.unscaled(p.z), digits)]
    }

    pub fn preamble(&mut self) -> String {
        let out = self.writer.preamble();
        // Silently, so that a lift before the first layer starts at the right height.
        self.writer.travel_to_z(self.c.z_offset, "", false);
        out
    }

    pub(crate) fn support_islands(&self) -> impl Iterator<Item = &'a ExPolygon> {
        self.current
            .and_then(|l| l.support)
            .into_iter()
            .flat_map(|s| s.islands.iter().chain(s.tree.iter().flat_map(|t| &t.base_areas)))
    }
}

/// Where the settings of each filament are, layer by layer.
#[derive(Clone, Default)]
pub(crate) struct Columns {
    /// Which of `filaments` a layer uses. Empty when every filament stays with its nozzle.
    rows: Vec<usize>,
    filaments: Vec<Vec<usize>>,
}
impl Columns {
    fn moves(&self) -> bool {
        !self.rows.is_empty()
    }
    fn row(&self, layer: usize) -> usize {
        self.rows.get(layer).copied().unwrap_or(0)
    }
    pub(crate) fn of(&self, filament: usize, layer: usize) -> usize {
        if !self.moves() {
            return filament;
        }
        // The original takes the first column when a layer says nothing about the filament.
        self.filaments[self.row(layer)].get(filament).copied().unwrap_or(0)
    }
}

/// The settings of the print with the nozzles that filaments have on each layer.
pub(crate) struct LayerNozzles {
    configs: Vec<PrintConfig>,
    pub(crate) columns: Columns,
    has_groups: bool,
    /// `Print::get_nozzle_config_index` of each filament, for each of `configs`.
    nozzle_columns: Vec<Vec<usize>>,
}
impl LayerNozzles {
    pub(crate) fn new(print: &Print) -> Self {
        let c = &print.settings.config;
        let groups = print.settings.nozzle_groups.clone().unwrap_or_default();
        let layered = !groups.layers.is_empty();
        let config = |groups: &NozzleGroups| {
            let mut own = c.clone();
            // Layers without filaments have empty maps.
            if !groups.map.is_empty() || layered {
                (own.filament_map, own.filament_volume_map) = (groups.extruders(), groups.volumes());
                own.filament_nozzle_map = groups.nozzle_map();
            }
            own
        };
        let mut kinds = vec![groups.clone()];
        let mut columns = Columns::default();
        if layered {
            for i in 0..groups.layers.len() {
                let known = kinds.iter().position(|k| k.map == groups.layers[i]);
                columns.rows.push(known.unwrap_or_else(|| {
                    kinds.push(groups.on_layer(i));
                    kinds.len() - 1
                }));
            }
            columns.filaments = kinds.iter().map(|k| filament_columns(c, k)).collect();
        }
        Self {
            configs: kinds.iter().map(config).collect(),
            columns,
            has_groups: print.settings.nozzle_groups.is_some(),
            nozzle_columns: kinds.iter().map(|k| nozzle_columns(print, k)).collect(),
        }
    }
    fn nozzle_column(&self, filament: usize, layer: usize) -> usize {
        if self.has_groups {
            self.nozzle_columns[self.columns.row(layer)].get(filament).copied().unwrap_or(0)
        } else {
            self.config(layer).get_extruder_index(filament)
        }
    }
    pub(crate) fn config(&self, layer: usize) -> &PrintConfig {
        &self.configs[self.columns.row(layer)]
    }
}

/// `Print::get_filament_config_indx` of each filament.
fn filament_columns(c: &PrintConfig, groups: &NozzleGroups) -> Vec<usize> {
    let column = |f: usize| {
        let nozzle = groups.nozzle(f)?;
        let drive = ExtruderType::from_i32(*get_at(&c.extruder_type, nozzle.extruder))?;
        let (names, ids) = (&c.filament_extruder_variant, &c.filament_self_index);
        Some(get_config_index_base(nozzle.volume, drive, f as i32 + 1, names, ids))
    };
    (0..groups.map.len()).map(|f| column(f).unwrap_or(0)).collect()
}

/// `Print::get_nozzle_config_index` of each filament.
fn nozzle_columns(print: &Print, groups: &NozzleGroups) -> Vec<usize> {
    let settings = &print.settings;
    if settings.nozzle_groups.is_none() {
        return vec![];
    }
    let r = &settings.default_region_config;
    let column = |nozzle: &Nozzle| {
        let drive = ExtruderType::from_i32(*get_at(&settings.config.extruder_type, nozzle.extruder));
        let id = nozzle.extruder as i32 + 1;
        let (names, ids) = (&r.print_extruder_variant, &r.print_extruder_id);
        get_config_index_base(nozzle.volume, drive.unwrap_or(ExtruderType::DirectDrive), id, names, ids)
    };
    (0..groups.map.len()).map(|f| groups.nozzle(f).map_or(0, column)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, option::Value};
    use orca_slicer::print::tool_ordering::{LayerTools, ToolOrdering};

    // OrcaSlicer v2.5.5, test_toolordering_nozzle_group.cpp:709.
    #[test]
    fn hybrid_nozzle_columns_follow_grouping_and_fall_back_to_the_extruder_slot() {
        use orca_config::enums::{
            ExtruderType::DirectDrive,
            NozzleVolumeType::{HighFlow, Standard},
        };

        let mut print = Print::default();
        print.settings.config.filament_map = vec![1, 2, 2];
        print.settings.config.extruder_type = vec![DirectDrive as i32; 2];
        let region = &mut print.settings.default_region_config;
        region.print_extruder_id = vec![1, 2, 2];
        region.print_extruder_variant =
            ["Direct Drive Standard", "Direct Drive Standard", "Direct Drive High Flow"].map(str::to_owned).to_vec();
        let nozzle = |extruder, volume| Nozzle { diameter: 0.4, volume, extruder };
        print.settings.nozzle_groups = Some(NozzleGroups {
            nozzles: vec![nozzle(0, Standard), nozzle(1, Standard), nozzle(1, HighFlow)],
            map: vec![0, 1, 2],
            ..Default::default()
        });
        let columns = |print: &Print| {
            let nozzles = LayerNozzles::new(print);
            [0, 1, 2].map(|f| nozzles.nozzle_column(f, 0))
        };
        assert_eq!(columns(&print), [0, 1, 2]);
        print.settings.nozzle_groups = None;
        assert_eq!(columns(&print), [0, 1, 1]);
    }

    // OrcaSlicer v2.5.5, test_toolordering_nozzle_group.cpp:1199.
    #[test]
    fn filaments_after_a_migrator_use_shifted_columns() {
        let mut config = DynamicConfig::full_print_config();
        let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
        for (key, value) in [
            ("nozzle_diameter", "0.4,0.4"),
            ("extruder_nozzle_stats", "Standard#1;Standard#1|High Flow#2"),
            ("extruder_type", "Direct Drive,Direct Drive"),
            ("nozzle_volume_type", "Standard,Hybrid"),
            (
                "extruder_variant_list",
                "Direct Drive Standard,Direct Drive High Flow;Direct Drive Standard,Direct Drive High Flow",
            ),
            ("print_extruder_id", "1,1,2,2"),
            (
                "print_extruder_variant",
                "Direct Drive Standard;Direct Drive High Flow;Direct Drive Standard;Direct Drive High Flow",
            ),
            ("filament_type", "PLA;PLA;PLA"),
            ("filament_diameter", "1.75,1.75,1.75"),
            ("filament_colour", "#FF0000;#00FF00;#0000FF"),
            ("filament_map", "1,2,2"),
            ("filament_self_index", "1,1,2,2,3,3"),
            (
                "filament_extruder_variant",
                "Direct Drive Standard;Direct Drive High Flow;Direct Drive Standard;Direct Drive High Flow;Direct Drive Standard;Direct Drive High Flow",
            ),
            ("nozzle_temperature", "200,210,220,230,240,250"),
            ("filament_retraction_length", "0.5,0.5,0.7,0.9,1.4,1.4"),
            ("retraction_length", "0.8,0.9,1.0,1.1"),
            ("fan_max_speed", "10,10,20,60,30,30"),
            ("additional_cooling_fan_speed", "1,1,2,6,3,3"),
            ("nozzle_temperature_range_high", "230,230,240,280,250,250"),
        ] {
            config.set_deserialize(key, value, &mut context).unwrap();
        }
        assert!(context.unrecognized_keys.is_empty());
        config
            .insert("filament_volume_map", Value::Ints(vec![orca_config::enums::NozzleVolumeType::Standard as i32; 3]));
        let mut print = Print::default();
        print.apply(Default::default(), config).unwrap();
        let group =
            NozzleGroups::stitched(&print.settings.config, vec![vec![0, 1, 1], vec![0, 2, 1]], vec![vec![0, 1, 2]; 2]);
        assert!(group.moves);
        print.settings.assign_nozzles(group).unwrap();
        let nozzles = LayerNozzles::new(&print);
        let index = |f, l| nozzles.columns.of(f, l);
        let resolved = &print.settings.config;
        assert_eq!(resolved.filament_self_index, [1, 2, 2, 3]);
        assert_eq!(resolved.nozzle_temperature, [200, 220, 230, 240]);
        assert_eq!([index(1, 0), index(1, 1), index(2, 0), index(2, 1)], [1, 2, 3, 3]);
        assert_eq!(resolved.retraction_length.len(), 4);
        assert!((resolved.retraction_length[3] - 1.4).abs() <= 1e-9);
        assert!((resolved.retraction_length[2] - 0.9).abs() <= 1e-9);
        assert_eq!(resolved.fan_max_speed, [10., 20., 60., 30.]);
        assert_eq!(resolved.fan_max_speed[index(1, 0)], 20.);
        assert_eq!(resolved.fan_max_speed[index(1, 1)], 60.);
        assert_eq!(resolved.additional_cooling_fan_speed[index(2, 1)], 3);
        assert_eq!(resolved.nozzle_temperature_range_high[index(2, 1)], 250);
        let mut ordering = ToolOrdering::default();
        ordering.layers.push(LayerTools::new(0.2));
        ordering.layers[0].extruders = vec![0, 2];
        assert_eq!(ordering.max_additional_fan(resolved), 3.);
        ordering.layers[0].extruders = vec![1];
        assert_eq!(ordering.max_additional_fan(resolved), 6.);
    }
}

#[cfg(test)]
mod upstream_writer {
    use super::*;

    #[test]
    fn generator_origin_can_be_set_and_translated() {
        let print = Print::default();
        let plate = Plate::default();
        let nozzles = LayerNozzles::new(&print);
        let mut exporter = Exporter::new(&print, &plate, PlaceholderParser::default(), &nozzles).unwrap();
        exporter.set_origin([10., 0.]);
        assert_eq!(exporter.origin, [10., 0.]);
        let [x, y] = exporter.origin;
        exporter.set_origin([x + 5., y + 5.]);
        assert_eq!(exporter.origin, [15., 5.]);
    }
}
