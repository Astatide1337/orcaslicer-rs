//! SupportParameters.hpp.
use crate::InterfaceCounts;
use orca_config::{
    enums::{
        InfillPattern as Pattern, SupportMaterialInterfacePattern as Interface, SupportMaterialPattern,
        SupportMaterialStyle as Style, SupportType,
    },
    static_config::{PrintConfig, PrintObjectConfig},
};
use orca_geometry::Scale;
use orca_slicer::{print::Layer, slicing::SlicingParameters};
use orca_toolpath::{Flow, FlowError, FlowRole, support_flow};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

pub struct SupportParameters {
    pub counts: InterfaceCounts,
    pub first: Flow,
    pub base: Flow,
    pub interface: Flow,
    pub bottom: Flow,
    pub raft: Flow,
    pub ironing_flow: Flow,
    pub width: f64,
    pub can_merge: bool,
    pub min_height: f64,
    pub gap_xy: f64,
    pub first_gap: f64,
    pub belt: Option<crate::BeltFloor>,
    pub slope: [f64; 2],
    pub grid_angle: f64,
    pub first_density: f32,
    pub alternate: bool,
    pub base_angle: f32,
    pub interface_angle: f32,
    pub top_spacing: f64,
    pub bottom_spacing: f64,
    pub top_density: f64,
    pub bottom_density: f64,
    pub raft_density: f64,
    pub spacing: f64,
    pub density: f64,
    pub style: Style,
    pub base_pattern: Pattern,
    pub interface_pattern: Pattern,
    pub raft_pattern: Pattern,
    pub contact_pattern: Pattern,
    pub sheath: bool,
    pub double_wall_area: f64,
    pub organic_walls: bool,
    pub raft_first_angle: f32,
    pub raft_base_angle: f32,
    pub raft_angle: f32,
    pub independent: bool,
    pub ironing: bool,
    pub interface_loops: bool,
    pub ironing_pattern: Pattern,
    pub ironing_spacing: f32,
    pub interface_mode: Interface,
}

pub struct ObjectSettings<'a> {
    pub config: &'a PrintObjectConfig,
    pub slicing: &'a SlicingParameters,
    pub layers: &'a [Layer],
    pub extruders: &'a [u32],
    pub bridge_ratios: &'a [f64],
    pub scale: Scale,
    pub bambu: bool,
}

impl InterfaceCounts {
    fn new(print: &PrintConfig, c: &PrintObjectConfig, p: &SlicingParameters) -> Self {
        let soluble = |id: i32| {
            id > 0
                && print
                    .filament_soluble
                    .get((id - 1) as usize)
                    .or(print.filament_soluble.first())
                    .is_some_and(|&v| v != 0)
        };
        let transition = soluble(c.support_interface_filament) && !soluble(c.support_filament);
        let different = c.support_interface_filament != 0 && c.support_interface_filament != c.support_filament;
        let top = c.support_interface_top_layers.max(0) as usize;
        let bottom = usize::try_from(c.support_interface_bottom_layers).unwrap_or(top);
        let extra = |count: usize, zero: bool| {
            if zero && transition { (count / 2).min(2) } else { usize::from(different && count > 1) }
        };
        Self {
            top,
            bottom,
            top_base: extra(top, p.zero_gap_interface_top),
            bottom_base: extra(bottom, p.zero_gap_interface_bottom),
        }
    }
}
fn style(c: &PrintObjectConfig) -> Style {
    match (c.support_type, c.support_style) {
        (SupportType::Tree | SupportType::TreeAuto, Style::Default | Style::Grid | Style::Snug) => Style::TreeOrganic,
        (SupportType::Tree | SupportType::TreeAuto, s) => s,
        (_, Style::Snug) => Style::Snug,
        _ => Style::Grid,
    }
}
fn angles(p: &SlicingParameters, base: f32, interface: f32) -> (f32, f32, f32) {
    if p.base_raft_layers > 1 {
        (interface, base, if p.interface_raft_layers.is_multiple_of(2) { interface + FRAC_PI_2 } else { interface })
    } else if p.base_raft_layers == 1 || p.interface_raft_layers > 1 {
        (base, 0., (interface as f64 + std::f64::consts::FRAC_PI_2) as f32)
    } else if p.interface_raft_layers == 1 {
        (FRAC_PI_2, 0., FRAC_PI_2)
    } else {
        (0., 0., 0.)
    }
}
impl SupportParameters {
    pub fn new(print: &PrintConfig, object: ObjectSettings) -> Result<Self, FlowError> {
        let c = object.config;
        let p = object.slicing;
        let counts = InterfaceCounts::new(print, c, p);
        let nozzle = |id| {
            print
                .nozzle_diameter_for_filament(id, object.bambu)
                .map(|x| x as f32)
                .ok_or(FlowError::Missing("nozzle_diameter"))
        };
        let base_nozzle = nozzle(c.support_filament)?;
        let widths = [print.initial_layer_line_width, c.support_line_width, c.line_width];
        let first = support_flow(
            FlowRole::SupportMaterial,
            base_nozzle,
            p.first_print_layer_height as f32,
            print.initial_layer_print_height as f32,
            &widths,
        )?;
        let normal =
            |role, nozzle| support_flow(role, nozzle, p.layer_height as f32, c.layer_height as f32, &widths[1..]);
        let base = normal(FlowRole::SupportMaterial, base_nozzle)?;
        let raft = normal(FlowRole::SupportMaterialInterface, nozzle(c.support_interface_filament)?)?;
        let ironing_flow = raft.with_height((raft.height as f64 * 0.01 * c.support_ironing_flow) as f32)?;
        let interface = if counts.top + counts.bottom == 0 { base } else { raft };
        if object.bridge_ratios.is_empty() {
            return Err(FlowError::Missing("bridge_flow"));
        }
        let ratio = object.bridge_ratios.iter().sum::<f64>() / object.bridge_ratios.len() as f64;
        let bottom = if p.zero_gap_interface_bottom || !c.thick_bridges {
            interface.with_flow_ratio(ratio)?
        } else {
            Flow::bridging_flow((ratio * interface.nozzle_diameter as f64) as f32, interface.nozzle_diameter)
        };
        let min_height = print
            .min_layer_height
            .iter()
            .copied()
            .chain(object.layers.iter().map(|l| l.height))
            .fold(object.scale.scaled(0.01) as f64, |a, b| a.min(b.max(0.01)));
        let (a, b) = (c.support_filament, c.support_interface_filament);
        let can_merge = a == b || ((a == 0 || b == 0) && object.extruders == [a.max(b) as u32]);
        let radians = |deg: f64| std::f32::consts::PI * deg as f32 / 180.;
        let base_angle = radians(c.support_angle);
        let interface_angle = radians(c.support_angle + 90.);
        let (raft_first_angle, raft_base_angle, raft_angle) = angles(p, base_angle, interface_angle);
        let spacing_density = |gap: f64, flow: Flow| {
            let spacing = gap + flow.spacing as f64;
            (spacing, (flow.spacing as f64 / spacing).min(1.))
        };
        let (spacing, density) = spacing_density(c.support_base_pattern_spacing, base);
        let gap = if c.support_ironing { 0. } else { c.support_interface_spacing };
        let (top_spacing, top_density) =
            if counts.top > 0 { spacing_density(gap, interface) } else { (spacing, density) };
        let (bottom_spacing, bottom_density) = spacing_density(c.support_bottom_interface_spacing, interface);
        let (_, raft_density) = spacing_density(gap, raft);
        let sheath = c.tree_support_wall_count > 0;
        let pattern = |density: f64| if density > 0.95 { Pattern::Rectilinear } else { Pattern::SupportBase };
        let base_pattern = if c.support_base_pattern == SupportMaterialPattern::Honeycomb {
            Pattern::Honeycomb
        } else if sheath {
            Pattern::Rectilinear
        } else {
            pattern(density)
        };
        let (zero, d) = if counts.top > 0 {
            (p.zero_gap_interface_top, top_density)
        } else {
            (p.zero_gap_interface_bottom, bottom_density)
        };
        let contact_pattern = match c.support_interface_pattern {
            Interface::Grid => Pattern::Grid,
            Interface::RectilinearInterlaced => Pattern::Rectilinear,
            Interface::SpiralInset => Pattern::SpiralInset,
            Interface::Concentric => Pattern::Concentric,
            Interface::Auto if zero => Pattern::Concentric,
            _ => pattern(d),
        };
        let diameter = print.nozzle_diameter_for_filament(b, false).ok_or(FlowError::Missing("nozzle_diameter"))?;
        let width = c.support_line_width.abs_value(diameter);
        let width = if width > 0. { width } else { c.line_width.abs_value(diameter) };
        let double_wall_area = match c.tree_support_wall_count {
            0 => 0.25 * object.scale.scale(5.).powi(2) * std::f64::consts::PI,
            n if n > 1 => 0.1,
            _ => f64::MAX,
        };
        Ok(Self {
            counts,
            first,
            base,
            interface,
            bottom,
            raft,
            ironing_flow,
            width,
            can_merge,
            min_height,
            gap_xy: c.support_object_xy_distance,
            first_gap: c.support_object_first_layer_gap,
            belt: crate::BeltFloor::new(p, print.belt_support_floor_offset),
            slope: [print.build_plate_tilt_y, print.build_plate_tilt_x].map(|a| a.clamp(-89., 89.).to_radians().tan()),
            grid_angle: std::f64::consts::PI * c.support_angle / 180.,
            first_density: (c.raft_first_layer_density * 0.01) as f32,
            alternate: c.support_base_pattern == SupportMaterialPattern::RectilinearGrid,
            base_angle,
            interface_angle,
            top_spacing,
            bottom_spacing,
            top_density,
            bottom_density,
            raft_density,
            spacing,
            density,
            style: style(c),
            base_pattern,
            interface_pattern: pattern(top_density),
            raft_pattern: pattern(raft_density),
            contact_pattern,
            sheath,
            double_wall_area,
            organic_walls: style(c) == Style::TreeOrganic
                && matches!(c.support_base_pattern, SupportMaterialPattern::None | SupportMaterialPattern::Default),
            raft_first_angle,
            raft_base_angle,
            raft_angle,
            independent: print.independent_support_layer_height,
            ironing: c.support_ironing,
            interface_loops: c.support_interface_loop_pattern,
            ironing_pattern: c.support_ironing_pattern,
            ironing_spacing: c.support_ironing_spacing.max(0.05) as f32,
            interface_mode: c.support_interface_pattern,
        })
    }
    pub fn raft_interface_angle(&self, id: usize) -> f32 {
        self.raft_angle + if id & 1 == 1 { -FRAC_PI_4 } else { FRAC_PI_4 }
    }
    pub fn support_interface_angle(&self, id: usize) -> f32 {
        match self.interface_mode {
            Interface::Rectilinear if self.style == Style::Snug => self.interface_angle - FRAC_PI_4,
            Interface::RectilinearInterlaced => self.interface_angle + if id & 1 == 1 { FRAC_PI_4 } else { -FRAC_PI_4 },
            Interface::Grid => self.base_angle,
            _ => self.interface_angle,
        }
    }
}
