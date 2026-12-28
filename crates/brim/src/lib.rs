//! Brim.cpp for flat beds. All geometry except the returned paths, areas and
//! islands is relative to the plate origin, in scaled coordinates.
mod area;
mod ears;
mod width;
use orca_config::{bed::BedExcludeRegion, enums::BrimType, static_config::PrintObjectConfig};
use orca_geometry::*;
use orca_model::BrimPoint;
use orca_toolpath::{ExtrusionAttributes, ExtrusionEntity, ExtrusionRole, Flow, FlowError};
use std::collections::BTreeMap;
pub use width::auto_width;

pub struct Group<'a> {
    pub slices: &'a [ExPolygon],
    /// Height of the merged transformed model part bounds, in mm.
    pub height: f64,
    /// Shortest material thermal length among the group volumes.
    pub thermal_length: f64,
}
#[derive(Default)]
pub struct Support<'a> {
    /// First-layer support fills covered by spacing, including for the bounding box.
    pub fills: &'a [Polygon],
    pub tree: Option<&'a [ExPolygon]>,
    pub enabled: bool,
}
pub struct Object<'a> {
    pub config: &'a PrintObjectConfig,
    /// One-based filament from the print order.
    pub filament: usize,
    pub groups: Vec<Group<'a>>,
    /// First layer lslices, before elephant-foot compensation.
    pub raw: &'a [ExPolygon],
    /// Post-processed first-layer slice surfaces by region.
    pub regions: &'a [Vec<ExPolygon>],
    pub shifts: &'a [Point],
    pub support: Support<'a>,
    pub ears: &'a [BrimPoint],
    /// First model instance, including translation for rejecting raised ears.
    pub transform: Transformation,
    pub center: Point,
    /// Adhesion of the last matching first-layer material, default 1.
    pub adhesion: f64,
    pub max_speed: f64,
    /// Reachable beds and collision volumes for the object's physical extruders.
    pub beds: &'a [Vec<Polygon>],
    pub exclusions: &'a [BedExcludeRegion],
}
impl Object<'_> {
    fn use_efc(&self) -> bool {
        let c = self.config;
        c.brim_use_efc_outline
            && c.elefant_foot_compensation > 0.
            && c.elefant_foot_compensation_layers > 0
            && c.raft_layers == 0
    }
}
pub struct Plate<'a> {
    /// In print object ID order. Map keys use indices into this slice.
    pub objects: &'a [Object<'a>],
    /// Zero-based filament order.
    pub extruders: &'a [usize],
    pub by_object: bool,
    pub combine: bool,
    pub flow: Flow,
    pub first_height: f64,
    pub scale: Scale,
    pub shift: Point,
    /// Translated, deduplicated wipe tower outer walls.
    pub tower: &'a [ExPolygon],
}
pub type Instance = (usize, usize);
#[derive(Default)]
pub struct Brim {
    pub islands: Vec<Polygon>,
    pub bounds: Vec<BoundingBox>,
    pub areas: BTreeMap<Instance, Vec<ExPolygon>>,
    pub by_instance: BTreeMap<Instance, Vec<ExtrusionEntity>>,
    pub by_object: BTreeMap<usize, Vec<ExtrusionEntity>>,
}

impl Plate<'_> {
    fn spacing(&self) -> f32 {
        self.flow.scaled_spacing(self.scale) as f32
    }
    fn round(&self) -> Join {
        Join::new(JoinType::Round, self.scale.scale(0.0125))
    }

    /// makeBrimInfillFromPlateCoordinates uses a zero shift.
    pub fn infill(&self, area: &[ExPolygon], shift: Point) -> Result<Vec<ExtrusionEntity>, FlowError> {
        let join = self.round();
        let spacing = self.spacing();
        if spacing <= 0. {
            return Err(FlowError::InvalidSpacing);
        }
        let simplify = |polys: &mut Vec<ExPolygon>| {
            for poly in polys {
                poly.douglas_peucker(join.limit)
            }
        };
        let mut polys = area.to_vec();
        simplify(&mut polys);
        polys = offset_ex(&polys, -0.5 * spacing, join);
        let mut loops = vec![];
        while !polys.is_empty() {
            simplify(&mut polys);
            loops.extend(polys.iter().flat_map(ExPolygon::contours).cloned());
            polys = offset_ex(&polys, -1.3 * spacing, join);
            simplify(&mut polys);
            polys = offset_ex(&polys, 0.3 * spacing, join);
        }
        // Each level is one closed ring. Neither reversal nor bridging of
        // open endpoints can change these polylines.
        let mut rings = union_pt_chained_outside_in(&loops);
        for p in &mut rings {
            p.translate(shift);
        }
        let attrs = ExtrusionAttributes {
            role: ExtrusionRole::Brim,
            mm3_per_mm: self.flow.mm3_per_mm()?,
            width: self.flow.width,
            height: self.first_height as f32,
        };
        let mut entities = vec![];
        attrs.append_loops(&mut entities, &rings);
        Ok(entities)
    }
}

pub fn make_brim(plate: &Plate<'_>) -> Result<Brim, FlowError> {
    let mut out = Brim::default();
    if plate.spacing() <= 0. {
        return Err(FlowError::InvalidSpacing);
    }
    if plate.extruders.is_empty() {
        return Ok(out);
    }
    area::collect(plate, &mut out);
    for (&key, area) in &mut out.areas {
        if !area.is_empty() {
            let paths = plate.infill(area, plate.shift)?;
            out.by_object.entry(key.0).or_default().extend_from_slice(&paths);
            out.by_instance.insert(key, paths);
        }
        for p in area {
            p.translate(plate.shift);
        }
    }
    Ok(out)
}
