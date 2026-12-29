//! What the heads of an IDEX or IQEX printer do on a plate, as the window shows it (PartPlate.cpp).
use super::*;
use orca_config::{
    DynamicConfig,
    imex::{
        ImexZoneLayout, PRIMARY, Role, ZoneBox, cfg_int, compute_imex_zone_layout, find_mode, group_by_gantry, parse,
        primary,
    },
};
use orca_geometry::Transformation;

fn moved(x: f64, y: f64) -> Transformation {
    let mut t = Transformation::default();
    t.set_offset([x, y, 0.]);
    t
}

impl PartPlate {
    /// The mode of the plate, or else that of the process preset.
    pub fn imex_mode<'a>(&'a self, c: &'a DynamicConfig) -> &'a str {
        let set = |c: &'a DynamicConfig| c.string("imex_parallel_mode").filter(|m| !m.is_empty() && *m != PRIMARY);
        set(&self.config).or_else(|| set(c)).unwrap_or(PRIMARY)
    }
    /// The zones of the heads, from the corner of the plate.
    pub fn imex_zones(&self, c: &DynamicConfig) -> ImexZoneLayout {
        ZoneBox::from_points(c.points("printable_area"))
            .map(|bed| compute_imex_zone_layout(c, self.imex_mode(c), "", bed))
            .unwrap_or_default()
    }
    /// Where the other heads print what is in the zone of the primary one, `calc_imex_ghosts`.
    pub fn imex_ghosts(&self, c: &DynamicConfig) -> Vec<(i32, Transformation)> {
        let zones = self.imex_zones(c);
        let Some(mode) = find_mode(c, self.imex_mode(c)).filter(|_| zones.primary_zone_box.is_some()) else {
            return vec![];
        };
        let Some(first) = primary(&mode.tools).filter(|_| c.bool("imex_firmware_managed_zones") != Some(true)) else {
            return vec![];
        };
        let row = cfg_int(c, "imex_tools_per_gantry").max(1);
        let groups = group_by_gantry(&mode.tools, row).groups;
        let bed = ZoneBox::from_points(c.points("printable_area")).map_or([0.; 2], ZoneBox::center);
        let center = |head| zones.head_zone_centers.get(&head).copied().unwrap_or_default();
        let from = center(first);
        let mut out = vec![];
        for (head, role) in parse(&mode.tools) {
            let group = groups.iter().find(|g| g.gantry_index == head / row && g.aggregate);
            if head == first
                || !matches!(role, Role::Copy | Role::Mirror)
                || group.is_some_and(|g| g.representative_phys != head)
            {
                continue;
            }
            let to = center(head);
            // A whole gantry follows the primary head along X.
            let by = [if group.is_some() { 0. } else { to[0] - from[0] }, to[1] - from[1]];
            let mut t = moved(by[0], by[1]);
            if role == Role::Mirror && by[0] * by[0] + by[1] * by[1] >= 1e-12 {
                // The heads of one gantry mirror each other sideways, those of two gantries front to back.
                let axis = usize::from(head / row != first / row);
                let mut middle = from;
                if axis == 0 && group.is_some() {
                    middle = [bed[0], from[1]];
                }
                t.matrix[axis][axis] = -1.;
                t.matrix[axis][3] += 2. * middle[axis];
            }
            // The transformation of the original works from the corner of the first plate.
            let [x, y, _] = self.origin;
            out.push((head, moved(x, y).compose(t).compose(moved(-x, -y))));
        }
        out
    }
}
