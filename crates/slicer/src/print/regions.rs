//! PrintApply.cpp: splits an object into regions of equal settings, by volume, height range and paint.
use super::region::{PrintRegion, feature_filaments, feature_filaments_mut, region_config_from_model_volume};
use super::{PrintSettings, Result};
use orca_config::DynamicConfig;
use orca_config::enums::FuzzySkinType;
use orca_config::static_config::{PrintRegionConfig, StaticConfig};
use orca_geometry::libstdcxx_sort::sort;
use orca_geometry::{EPSILON, Transformation, Vec3f};
use orca_mesh::IndexedTriangleSet;
use orca_model::{LayerConfigRanges, Model, ModelObject, ModelVolume, ModelVolumeType, ObjectId};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extents {
    pub min: Vec3f,
    pub max: Vec3f,
}
impl Extents {
    fn point(p: Vec3f) -> Self {
        Self { min: p, max: p }
    }
    fn extend(&mut self, p: Vec3f) {
        for ((v, min), max) in p.into_iter().zip(&mut self.min).zip(&mut self.max) {
            if v < *min {
                *min = v;
            }
            if v > *max {
                *max = v;
            }
        }
    }
    fn merge(&mut self, b: &Self) {
        self.extend(b.min);
        self.extend(b.max);
    }
    fn grow(&mut self, xy: f32) {
        for (i, d) in [xy, xy, EPSILON as f32].into_iter().enumerate() {
            self.min[i] -= d;
            self.max[i] += d;
        }
    }
    fn overlaps(&self, b: &Self, axes: usize) -> bool {
        (0..axes).all(|i| self.min[i] <= b.max[i] && b.min[i] <= self.max[i])
    }
    pub fn overlaps_xy(&self, b: &Self) -> bool {
        self.overlaps(b, 2)
    }
}

/// A volume with the region it prints in, or that it changes, within a height range.
#[derive(Clone, Debug)]
pub struct VolumeRegion {
    /// Index into the volumes of the model object.
    pub volume: usize,
    /// For a modifier, the volume region that it changes.
    pub parent: Option<usize>,
    /// Index into the regions of the object. A negative volume has none.
    pub region: Option<usize>,
    pub bbox: Extents,
}
#[derive(Clone, Copy, Debug)]
pub struct PaintedRegion {
    /// Counted from 1.
    pub filament: u32,
    /// The volume region that is painted.
    pub parent: usize,
    pub region: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FuzzySkinParent {
    Volume(usize),
    Painted(usize),
}
#[derive(Clone, Copy, Debug)]
pub struct FuzzySkinRegion {
    pub parent: FuzzySkinParent,
    pub region: usize,
}

#[derive(Clone, Debug)]
pub struct LayerRangeRegions {
    /// Compensated for shrinkage.
    pub heights: [f64; 2],
    pub config: Option<DynamicConfig>,
    /// The volumes that reach into the range, by index into the volumes of the object.
    pub extents: Vec<(usize, Extents)>,
    pub volumes: Vec<VolumeRegion>,
    pub painted: Vec<PaintedRegion>,
    pub fuzzy_skin: Vec<FuzzySkinRegion>,
}
impl LayerRangeRegions {
    pub fn extents_of(&self, volume: usize) -> Option<&Extents> {
        self.extents.iter().find(|(v, _)| *v == volume).map(|(_, e)| e)
    }
    /// The extents of a region, for a modifier together with those of everything below it.
    fn extents_with_parents(&self, model: &ModelObject, mut region: usize) -> Extents {
        let mut out = self.volumes[region].bbox;
        while !model.volumes[self.volumes[region].volume].is_model_part() {
            let Some(parent) = self.volumes[region].parent else { break };
            out.merge(&self.volumes[parent].bbox);
            region = parent;
        }
        out
    }
    pub fn fuzzy_skin_parent_region(&self, fuzzy: &FuzzySkinRegion) -> usize {
        match fuzzy.parent {
            FuzzySkinParent::Volume(i) => self.volumes[i].region.expect("not a negative volume"),
            FuzzySkinParent::Painted(i) => self.painted[i].region,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PrintObjectRegions {
    pub all: Vec<PrintRegion>,
    /// Sorted and without gaps, from the bottom to infinity.
    pub ranges: Vec<LayerRangeRegions>,
}
impl PrintObjectRegions {
    /// The range that a layer cut at `z` belongs to.
    pub fn range_at(&self, z: f64) -> &LayerRangeRegions {
        self.ranges.iter().find(|r| r.heights[1] > z + EPSILON).expect("the last range has no end")
    }
}

pub(super) fn solid_or_modifier(volume: &ModelVolume) -> bool {
    use ModelVolumeType::{ModelPart, NegativeVolume, ParameterModifier};
    matches!(volume.kind, ModelPart | NegativeVolume | ParameterModifier)
}
fn is_modifier(volume: &ModelVolume) -> bool {
    volume.kind == ModelVolumeType::ParameterModifier
}

/// Turns ranges that may overlap or leave gaps into ones that do not. The first range wins.
fn separate_ranges(ranges: &LayerConfigRanges, compensation: f64) -> Vec<LayerRangeRegions> {
    let mut out: Vec<([f64; 2], Option<DynamicConfig>)> = vec![];
    let mut last = 0.;
    for ([lo, hi], config) in ranges.iter() {
        if *hi > last {
            let lo = lo.max(0.);
            if lo > last + EPSILON {
                out.push(([last, lo], None));
                last = lo;
            }
            if *hi > last + EPSILON {
                out.push(([last, *hi], Some(config.clone())));
                last = *hi;
            }
        }
    }
    match out.last_mut() {
        None => out.push(([0., f64::MAX], None)),
        Some((heights, None)) => heights[1] = f64::MAX,
        Some((heights, _)) => {
            let top = heights[1];
            out.push(([top, f64::MAX], None));
        }
    }
    out.into_iter()
        .map(|([lo, hi], config)| LayerRangeRegions {
            heights: [lo * compensation, if hi == f64::MAX { hi } else { hi * compensation }],
            config,
            extents: vec![],
            volumes: vec![],
            painted: vec![],
            fuzzy_skin: vec![],
        })
        .collect()
}

fn transformed_extents(mesh: &IndexedTriangleSet, t: Transformation) -> Option<Extents> {
    let mut points = mesh.indices().iter().flatten().map(|&i| t.transform_point_f32(mesh.vertices()[i]));
    let mut out = Extents::point(points.next()?);
    points.for_each(|p| out.extend(p));
    Some(out)
}

/// The extents of the part of a mesh inside each height range.
fn extents_in_ranges(mesh: &IndexedTriangleSet, t: Transformation, ranges: &[[f64; 2]]) -> Vec<Option<Extents>> {
    let mut out: Vec<Option<Extents>> = vec![None; ranges.len()];
    for face in mesh.indices() {
        let p = face.map(|i| t.transform_point_f32(mesh.vertices()[i]));
        for (extents, &[lo, hi]) in out.iter_mut().zip(ranges) {
            let mut add = |p| match extents {
                Some(e) => e.extend(p),
                None => *extents = Some(Extents::point(p)),
            };
            for i in 0..3 {
                let (mut a, mut b) = (p[(i + 2) % 3], p[i]);
                if a[2] > b[2] {
                    std::mem::swap(&mut a, &mut b);
                }
                let (za, zb) = (f64::from(a[2]), f64::from(b[2]));
                if zb <= lo || za >= hi {
                    continue;
                }
                let span = b[2] - a[2];
                let cut = |z: f64| {
                    let t = ((z - za) / f64::from(span)) as f32;
                    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, z as f32]
                };
                if za < lo {
                    add(cut(lo));
                    add(if zb > hi { cut(hi) } else { b });
                } else if zb > hi {
                    add(cut(hi));
                    add(a);
                } else {
                    add(a);
                    add(b);
                }
            }
        }
    }
    out
}

/// What the regions of one model object depend on besides its volumes.
pub(super) struct RegionInput<'a> {
    pub model: &'a Model,
    pub object: &'a ModelObject,
    pub settings: &'a PrintSettings,
    pub variants: &'a [i32],
    pub trafo: Transformation,
    pub xy_contour_compensation: f32,
    /// Counted from 1.
    pub painting_filaments: &'a [u32],
    pub fuzzy_skin_painted: bool,
    /// Mixed filaments whose gradient runs over each part alone.
    pub gradient_per_part: &'a [bool],
}

impl RegionInput<'_> {
    pub(super) fn volume_config(
        &self,
        parent: &PrintRegionConfig,
        range: Option<&DynamicConfig>,
        volume: &ModelVolume,
    ) -> Result<PrintRegionConfig> {
        let material = |id: &str| self.model.materials.get(id).map(|m| m.config.clone());
        let filaments = self.settings.config.filament_diameter.len();
        Ok(region_config_from_model_volume(parent, range, (self.object, volume), &material, filaments, self.variants)?)
    }

    fn set_extents(&self, ranges: &mut [LayerRangeRegions]) {
        let painted = self.settings.config.filament_diameter.len() > 1
            && self.object.volumes.iter().any(|v| !v.mmu_segmentation_facets.is_empty());
        let offset = if painted { 0. } else { self.xy_contour_compensation.max(0.) };
        let mut trafo = self.trafo;
        let z = trafo.offset()[2];
        trafo.set_offset([0., 0., z]);
        let heights: Vec<_> = ranges.iter().map(|r| [r.heights[0] - EPSILON, r.heights[1] + EPSILON]).collect();
        for (i, volume) in self.object.volumes.iter().enumerate().filter(|(_, v)| solid_or_modifier(v)) {
            let t = trafo.compose(volume.transform);
            let extents = if ranges.len() == 1 {
                vec![transformed_extents(&volume.mesh, t)]
            } else {
                extents_in_ranges(&volume.mesh, t, &heights)
            };
            for (range, extents) in ranges.iter_mut().zip(extents) {
                if let Some(mut extents) = extents {
                    extents.grow(offset);
                    range.extents.push((i, extents));
                }
            }
        }
    }

    pub(super) fn generate(&self) -> Result<PrintObjectRegions> {
        let belt = self.settings.config.belt_printer;
        let compensation = if belt { 1. } else { self.settings.shrinkage_compensation[2] };
        let mut ranges = separate_ranges(&self.object.layer_config_ranges, compensation);
        self.set_extents(&mut ranges);
        let mut all: Vec<PrintRegion> = vec![];
        let defaults = &self.settings.default_region_config;

        // A gradient is only split between parts when there are at least two of them.
        let per_part = |f: i32| f >= 1 && self.gradient_per_part.get(f as usize - 1) == Some(&true);
        let mut users = vec![0; self.gradient_per_part.len()];
        if !users.is_empty() {
            for volume in self.object.volumes.iter().filter(|v| v.is_model_part()) {
                let config = self.volume_config(defaults, ranges[0].config.as_ref(), volume)?;
                for f in feature_filaments(&config).into_iter().filter(|&f| per_part(f)) {
                    users[f as usize - 1] += 1;
                }
            }
        }
        let gradient_volume = |config: &PrintRegionConfig, volume: &ModelVolume| {
            let split = feature_filaments(config).into_iter().any(|f| per_part(f) && users[f as usize - 1] >= 2);
            split.then_some(volume.id)
        };

        for (i, volume) in self.object.volumes.iter().enumerate().filter(|(_, v)| solid_or_modifier(v)) {
            for range in &mut ranges {
                let Some(&bbox) = range.extents_of(i) else { continue };
                let mut add = |parent, region| range.volumes.push(VolumeRegion { volume: i, parent, region, bbox });
                if volume.is_model_part() {
                    let config = self.volume_config(defaults, range.config.as_ref(), volume)?;
                    let tag = gradient_volume(&config, volume);
                    add(None, Some(find_or_add(&mut all, config, tag)));
                    continue;
                }
                if !is_modifier(volume) {
                    add(None, None);
                    continue;
                }
                // Modifiers stack: this one may change the regions of parts and of earlier modifiers.
                let mut added = false;
                let mut unchanged_part = None;
                for parent in (0..range.volumes.len()).rev() {
                    let Some(region) = range.volumes[parent].region else { continue };
                    if !range.extents_with_parents(self.object, parent).overlaps(&bbox, 3) {
                        continue;
                    }
                    let config = self.volume_config(&all[region].config, None, volume)?;
                    if !config.same(&all[region].config) {
                        added = true;
                        let region = Some(find_or_add(&mut all, config, None));
                        range.volumes.push(VolumeRegion { volume: i, parent: Some(parent), region, bbox });
                    } else if unchanged_part.is_none()
                        && self.object.volumes[range.volumes[parent].volume].is_model_part()
                    {
                        unchanged_part = Some((parent, region));
                    }
                }
                if let Some((parent, region)) = unchanged_part.filter(|_| !added) {
                    // It changes nothing now, but its settings may change later.
                    range.volumes.push(VolumeRegion { volume: i, parent: Some(parent), region: Some(region), bbox });
                }
            }
        }

        for range in &mut ranges {
            for &filament in self.painting_filaments {
                for parent in 0..range.volumes.len() {
                    let Some(region) = range.volumes[parent].region else { continue };
                    let mut config = all[region].config.clone();
                    feature_filaments_mut(&mut config).into_iter().for_each(|f| *f = filament as i32);
                    let region = find_or_add(&mut all, config, None);
                    range.painted.push(PaintedRegion { filament, parent, region });
                }
            }
            let volumes = &range.volumes;
            sort(&mut range.painted, |r| (volumes[r.parent].region, r.filament));
        }
        if self.fuzzy_skin_painted {
            for range in &mut ranges {
                let volumes =
                    range.volumes.iter().enumerate().filter_map(|(i, v)| Some((FuzzySkinParent::Volume(i), v.region?)));
                let painted = range.painted.iter().enumerate().map(|(i, p)| (FuzzySkinParent::Painted(i), p.region));
                let parents: Vec<_> = volumes.chain(painted).collect();
                let mut fuzzy: Vec<_> = parents
                    .into_iter()
                    .map(|(parent, old)| {
                        let mut config = all[old].config.clone();
                        if config.fuzzy_skin != FuzzySkinType::DisabledFuzzy {
                            config.fuzzy_skin = FuzzySkinType::All;
                        }
                        (old, FuzzySkinRegion { parent, region: find_or_add(&mut all, config, None) })
                    })
                    .collect();
                sort(&mut fuzzy, |f| f.0);
                range.fuzzy_skin = fuzzy.into_iter().map(|(_, r)| r).collect();
            }
        }
        Ok(PrintObjectRegions { all, ranges })
    }
}

fn find_or_add(all: &mut Vec<PrintRegion>, config: PrintRegionConfig, gradient_volume: Option<ObjectId>) -> usize {
    all.iter().position(|r| r.gradient_volume == gradient_volume && r.config.same(&config)).unwrap_or_else(|| {
        all.push(PrintRegion { config, gradient_volume });
        all.len() - 1
    })
}
