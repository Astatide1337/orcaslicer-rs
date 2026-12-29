use crate::{ArrangeParams, ArrangePolygon, Bed, arrange};
use orca_config::{
    DynamicConfig, Value,
    enums::BrimType,
    imex::{ImexZoneLayout, PRIMARY, ZoneBox, compute_imex_zone_layout},
};
use orca_geometry::{BoundingBox, EPSILON, ExPolygon, FillRule, Point, Scale, intersection_filled};
use std::slice::from_ref;

const MAX_NUM_PLATES: usize = 36;
const FENCE: &str = "IMEXOutsidePrimaryZone";
const STRIP: &str = "IMEXCollisionZone";

#[derive(Clone, Debug, PartialEq)]
pub struct ImexArrangeZones {
    pub primary_zone: ZoneBox,
    pub collision_zones: Vec<ZoneBox>,
}

pub fn imex_arrange_zones(layout: &ImexZoneLayout) -> Option<ImexArrangeZones> {
    Some(ImexArrangeZones {
        primary_zone: layout.primary_zone_box?,
        collision_zones: layout
            .collision_zones
            .iter()
            .map(|b| ZoneBox::new([b.min[0], b.min[1]], [b.max[0], b.max[1]]))
            .collect(),
    })
}

#[derive(Clone, Debug, Default)]
pub struct ImexArrangeInput {
    pub beds: Vec<Option<ImexArrangeZones>>,
    pub adds_plates: bool,
    pub added_plate: Option<ImexArrangeZones>,
    pub brim: f64,
}

impl ImexArrangeInput {
    pub fn read_config(&mut self, cfg: &DynamicConfig) {
        self.added_plate = None;
        if self.adds_plates
            && let Some(Value::Points(points)) = cfg.get("printable_area").map(|opt| &opt.value)
            && let Some(bed) = ZoneBox::from_points(points)
        {
            let mode = cfg.string("imex_parallel_mode").unwrap_or_default();
            self.added_plate = imex_arrange_zones(&compute_imex_zone_layout(cfg, PRIMARY, mode, bed));
        }
        self.brim = match cfg.enumeration("brim_type") {
            None | Some(BrimType::NoBrim | BrimType::InnerOnly) => 0.,
            Some(_) => cfg.float("brim_width").unwrap_or_default() + cfg.float("brim_object_gap").unwrap_or_default(),
        };
    }
}

pub struct ImexArranger {
    bed: Bed,
    shared_room: Option<BoundingBox>,
    adds_plates: bool,
    rooms: Vec<(i32, Option<BoundingBox>)>,
    keep_outs: Vec<ArrangePolygon>,
}

impl ImexArranger {
    /// The bed has already been shrunk by the bed-edge margins.
    pub fn new(input: &ImexArrangeInput, params: &ArrangeParams, bed: &Bed) -> Self {
        let scale = params.scale;
        let [x, y] = params.bed_shrink.map(|m| scale.scaled_f32(m.max(0.)));
        let margin = Point::new(x, y);
        let brim = scale.scaled(input.brim);
        let strip_margin = margin + Point::new(brim, brim);
        let bounds = bed.bounds();
        let room = |zone| {
            let zone = inset(scaled(zone, scale), margin);
            let b = BoundingBox::new(
                Point::new(zone.min.x.max(bounds.min.x), zone.min.y.max(bounds.min.y)),
                Point::new(zone.max.x.min(bounds.max.x), zone.max.y.min(bounds.max.y)),
            );
            b.defined.then_some(b)
        };
        let shared_room = input.beds.first().and_then(Option::as_ref).and_then(|first| {
            let matches = |other: Option<&ImexArrangeZones>| {
                other.is_some_and(|z| {
                    let a = first.primary_zone;
                    let b = z.primary_zone;
                    (0..2).all(|i| (a.min[i] - b.min[i]).abs() < EPSILON && (a.max[i] - b.max[i]).abs() < EPSILON)
                })
            };
            if input.beds.iter().all(|b| matches(b.as_ref()))
                && (!input.adds_plates || matches(input.added_plate.as_ref()))
            {
                room(first.primary_zone)
            } else {
                None
            }
        });
        let added = input.added_plate.as_ref().filter(|_| input.adds_plates);
        let zones = input.beds.iter().map(Option::as_ref).chain((input.beds.len()..MAX_NUM_PLATES).map(|_| added));
        let mut out =
            Self { bed: bed.clone(), shared_room, adds_plates: input.adds_plates, rooms: vec![], keep_outs: vec![] };
        for (idx, zones) in zones.enumerate().filter_map(|(idx, zones)| Some((idx as i32, zones?))) {
            out.rooms.push((idx, room(zones.primary_zone)));
            if shared_room.is_none() {
                let zone = inset(scaled(zones.primary_zone, scale), margin);
                for fence in boxes_around(bounds, zone).into_iter().filter(|b| b.defined) {
                    out.keep_outs.push(keep_out(idx, fence, FENCE));
                }
            }
            for &strip in &zones.collision_zones {
                out.keep_outs.push(keep_out(idx, inset(scaled(strip, scale), -strip_margin), STRIP));
            }
        }
        out
    }

    pub fn active(&self) -> bool {
        !self.rooms.is_empty()
    }

    pub fn bed_shape(&self) -> Bed {
        self.shared_room.map_or_else(|| self.bed.clone(), Bed::Box)
    }

    pub fn add_keep_outs(&self, fixed: &mut Vec<ArrangePolygon>) {
        fixed.extend_from_slice(&self.keep_outs);
    }

    fn crosses_keep_out(&self, part: &ArrangePolygon, bed_idx: i32) -> bool {
        let hull = part.transformed_poly().contour;
        self.keep_outs
            .iter()
            .filter(|p| p.bed_idx == bed_idx)
            .any(|p| !intersection_filled(from_ref(&hull), from_ref(&p.poly.contour), FillRule::NonZero).is_empty())
    }

    pub fn finish(
        &self,
        items: &mut [ArrangePolygon],
        before: &[ArrangePolygon],
        fixed: &[ArrangePolygon],
        params: &ArrangeParams,
    ) {
        for part in items.iter_mut() {
            if self.crosses_keep_out(part, part.bed_idx) {
                part.bed_idx = -1;
            }
        }
        if self.shared_room.is_some() || !self.adds_plates {
            return;
        }

        for &(bed, room) in &self.rooms {
            let Some(room) = room else { continue };
            let on_bed: Vec<_> = (0..items.len()).filter(|&i| items[i].bed_idx == bed).collect();
            if on_bed.is_empty() {
                continue;
            }
            let mut parts: Vec<_> = on_bed.iter().map(|&i| on_first_bed(&before[i])).collect();
            let bed_fixed: Vec<_> =
                fixed.iter().filter(|p| p.bed_idx == bed && p.name != FENCE).map(on_first_bed).collect();
            arrange(&mut parts, &bed_fixed, &Bed::Box(room), params, &mut ());
            if parts.iter().any(|p| p.bed_idx != 0 || p.itemid >= parts.len() || self.crosses_keep_out(p, bed)) {
                continue;
            }
            let mut ids: Vec<_> = on_bed.iter().map(|&i| items[i].itemid).collect();
            ids.sort_unstable();
            for (i, p) in on_bed.into_iter().zip(parts) {
                (items[i].translation, items[i].rotation, items[i].itemid) = (p.translation, p.rotation, ids[p.itemid]);
            }
        }
    }
}

fn on_first_bed(p: &ArrangePolygon) -> ArrangePolygon {
    ArrangePolygon { bed_idx: 0, ..p.clone() }
}

fn scaled(b: ZoneBox, scale: Scale) -> BoundingBox {
    let point = |[x, y]: [f64; 2]| Point::new(scale.scaled(x), scale.scaled(y));
    BoundingBox::new(point(b.min), point(b.max))
}

fn inset(b: BoundingBox, by: Point) -> BoundingBox {
    BoundingBox::new(b.min + by, b.max - by)
}

fn boxes_around(bed: BoundingBox, zone: BoundingBox) -> [BoundingBox; 4] {
    let x0 = zone.min.x.max(bed.min.x);
    let x1 = zone.max.x.min(bed.max.x);
    let rect = |x0, y0, x1, y1| BoundingBox::new(Point::new(x0, y0), Point::new(x1, y1));
    [
        rect(bed.min.x, bed.min.y, zone.min.x, bed.max.y),
        rect(zone.max.x, bed.min.y, bed.max.x, bed.max.y),
        rect(x0, bed.min.y, x1, zone.min.y),
        rect(x0, zone.max.y, x1, bed.max.y),
    ]
}

fn keep_out(bed_idx: i32, b: BoundingBox, name: &str) -> ArrangePolygon {
    ArrangePolygon {
        poly: ExPolygon { contour: b.polygon(), holes: vec![] },
        is_virt_object: true,
        bed_idx,
        height: 1.,
        name: name.to_owned(),
        ..Default::default()
    }
}
