use super::{PRIMARY, Role, cfg_enum, cfg_float, cfg_int, find_mode, group_by_gantry, parse, primary};
use crate::option::Vec2d;
use crate::{DynamicConfig, enums::ImexToolLayout};
use orca_geometry::BoundingBoxf3;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoneBox {
    pub min: Vec2d,
    pub max: Vec2d,
}

impl ZoneBox {
    pub const fn new(min: Vec2d, max: Vec2d) -> Self {
        Self { min, max }
    }

    pub fn from_points(points: &[Vec2d]) -> Option<Self> {
        let &first = points.first()?;
        let mut bounds = Self::new(first, first);
        for p in points {
            for (i, &value) in p.iter().enumerate() {
                bounds.min[i] = bounds.min[i].min(value);
                bounds.max[i] = bounds.max[i].max(value);
            }
        }
        Some(bounds)
    }

    pub fn center(self) -> Vec2d {
        std::array::from_fn(|i| (self.min[i] + self.max[i]) * 0.5)
    }

    fn full_height(self) -> BoundingBoxf3 {
        let [x0, y0] = self.min;
        let [x1, y1] = self.max;
        BoundingBoxf3::new([x0, y0, -1.], [x1, y1, 1e4])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImexZoneLayout {
    pub primary_head: i32,
    /// Aggregated heads retain their own cell centers. Their painted zone uses the primary column.
    pub head_zone_centers: BTreeMap<i32, Vec2d>,
    pub primary_zone_box: Option<ZoneBox>,
    pub copy_zones: Vec<ZoneBox>,
    pub mirror_zones: Vec<ZoneBox>,
    pub secondary_zone_boxes: Vec<BoundingBoxf3>,
    pub collision_zones: Vec<BoundingBoxf3>,
    pub margin_bands: Vec<ZoneBox>,
}

impl Default for ImexZoneLayout {
    fn default() -> Self {
        Self {
            primary_head: -1,
            head_zone_centers: BTreeMap::new(),
            primary_zone_box: None,
            copy_zones: vec![],
            mirror_zones: vec![],
            secondary_zone_boxes: vec![],
            collision_zones: vec![],
            margin_bands: vec![],
        }
    }
}

pub fn compute_imex_zone_layout(
    cfg: &DynamicConfig,
    plate_mode: &str,
    process_mode: &str,
    bed: ZoneBox,
) -> ImexZoneLayout {
    let mut out = ImexZoneLayout::default();
    let mode = if plate_mode == PRIMARY && !process_mode.is_empty() { process_mode } else { plate_mode };
    if !cfg.bool("is_imex").unwrap_or(false) || mode == PRIMARY || mode.is_empty() {
        return out;
    }
    let cols = cfg_int(cfg, "imex_tools_per_gantry").max(1);
    let rows = cfg_int(cfg, "imex_gantry_count").max(1);
    if cols == 1 && rows == 1 {
        return out;
    }
    let Some(mode) = find_mode(cfg, mode) else { return out };
    let Some(head) = primary(&mode.tools).filter(|h| h / cols < rows) else { return out };
    out.primary_head = head;

    use ImexToolLayout::*;
    let layout = cfg_enum::<ImexToolLayout>(cfg, "imex_tool_layout");
    let cell = |h| {
        let (x, y) = (h % cols, h / cols);
        [
            if matches!(layout, FrontRight | RearRight) { cols - 1 - x } else { x },
            if matches!(layout, RearLeft | RearRight) { rows - 1 - y } else { y },
        ]
    };
    let pri = cell(head);
    let roles: BTreeMap<_, _> = parse(&mode.tools)
        .into_iter()
        .filter(|&(h, r)| h != head && h / cols < rows && matches!(r, Role::Copy | Role::Mirror))
        .chain([(head, Role::Primary)])
        .collect();
    let grouping = group_by_gantry(&mode.tools, cols);
    let aggregate: BTreeMap<_, _> =
        grouping.groups.into_iter().filter(|g| g.aggregate).map(|g| (g.gantry_index, g.representative_phys)).collect();
    let mut axes = [BTreeSet::new(), BTreeSet::new()];
    let (mut copy, mut mirror) = (BTreeSet::new(), BTreeSet::new());
    for (&h, &role) in &roles {
        let mut pos = cell(h);
        for (occupied, coordinate) in axes.iter_mut().zip(pos) {
            occupied.insert(coordinate);
        }
        if let Some(&representative) = aggregate.get(&(h / cols)) {
            if h != representative {
                continue;
            }
            pos[0] = pri[0];
        }
        match role {
            Role::Copy => {
                copy.insert(pos);
            }
            Role::Mirror => {
                mirror.insert(pos);
            }
            Role::Primary | Role::Span => {}
        }
    }

    let index: [_; 2] = axes.map(|axis| axis.into_iter().zip(0_i32..).collect::<BTreeMap<_, _>>());
    let width: [_; 2] = std::array::from_fn(|i| (bed.max[i] - bed.min[i]) / index[i].len() as f64);
    let rank = |p: [i32; 2]| std::array::from_fn::<_, 2, _>(|i| index[i][&p[i]]);
    let separation: [_; 2] = std::array::from_fn(|i| copy.iter().chain(&mirror).any(|p| p[i] != pri[i]));
    let rect = |p| {
        let k = rank(p);
        let bound = |i, end| bed.min[i] + (f64::from(k[i]) + end) * width[i];
        ZoneBox::new(
            std::array::from_fn(|i| if separation[i] { bound(i, 0.) } else { bed.min[i] }),
            std::array::from_fn(|i| if separation[i] { bound(i, 1.) } else { bed.max[i] }),
        )
    };
    out.head_zone_centers = roles
        .keys()
        .map(|&h| {
            let k = rank(cell(h));
            (h, std::array::from_fn(|i| bed.min[i] + (f64::from(k[i]) + 0.5) * width[i]))
        })
        .collect();

    let primary_box = rect(pri);
    out.primary_zone_box = Some(primary_box);
    out.copy_zones = copy.into_iter().map(rect).collect();
    out.mirror_zones = mirror.iter().copied().map(rect).collect();
    out.secondary_zone_boxes = out.copy_zones.iter().chain(&out.mirror_zones).map(|b| b.full_height()).collect();

    let clearance = ["imex_nozzle_clearance_x", "imex_nozzle_clearance_y"].map(|key| cfg_float(cfg, key));
    let margin = cfg_float(cfg, "imex_carriage_margin");
    let pri_rank = rank(pri);
    for (axis, direction) in [(0, 1), (0, -1), (1, 1), (1, -1)] {
        let size = clearance[axis];
        let mut adjacent = pri_rank;
        adjacent[axis] += direction;
        if size > 0. && mirror.iter().any(|&p| rank(p) == adjacent) {
            let mut strip = primary_box;
            let mut band = primary_box;
            if direction > 0 {
                strip.min[axis] = strip.max[axis] - size;
                band.max[axis] = strip.min[axis];
                band.min[axis] = band.max[axis] - margin;
            } else {
                strip.max[axis] = strip.min[axis] + size;
                band.min[axis] = strip.max[axis];
                band.max[axis] = band.min[axis] + margin;
            }
            out.collision_zones.push(strip.full_height());
            if margin > 0. {
                out.margin_bands.push(band);
            }
        }
    }
    out
}

pub fn compute_imex_slice_offset(firmware_managed: bool, mode: &str, zone: Option<ZoneBox>) -> Vec2d {
    if firmware_managed && !mode.is_empty() && mode != PRIMARY {
        zone.map_or([0.; 2], ZoneBox::center)
    } else {
        [0.; 2]
    }
}
