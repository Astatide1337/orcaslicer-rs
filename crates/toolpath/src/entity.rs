//! ExtrusionEntity.cpp, ExtrusionEntityCollection.cpp and ShortestPath.cpp.
use crate::{Flow, FlowError};
use orca_geometry::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ExtrusionRole {
    None,
    Perimeter,
    ExternalPerimeter,
    OverhangPerimeter,
    InternalInfill,
    SolidInfill,
    TopSolidInfill,
    BottomSurface,
    Ironing,
    BridgeInfill,
    InternalBridgeInfill,
    GapFill,
    Skirt,
    Brim,
    SupportMaterial,
    SupportMaterialInterface,
    SupportTransition,
    WipeTower,
    Custom,
    Mixed,
}
impl ExtrusionRole {
    pub fn is_perimeter(self) -> bool {
        matches!(self, Self::Perimeter | Self::ExternalPerimeter | Self::OverhangPerimeter)
    }
    pub fn is_solid_infill(self) -> bool {
        matches!(
            self,
            Self::SolidInfill
                | Self::TopSolidInfill
                | Self::BottomSurface
                | Self::Ironing
                | Self::BridgeInfill
                | Self::InternalBridgeInfill
        )
    }
    pub fn is_infill(self) -> bool {
        self.is_solid_infill() || self == Self::InternalInfill
    }
    pub fn is_bridge(self) -> bool {
        matches!(self, Self::BridgeInfill | Self::InternalBridgeInfill | Self::OverhangPerimeter)
    }
    pub fn is_support(self) -> bool {
        matches!(self, Self::SupportMaterial | Self::SupportMaterialInterface | Self::SupportTransition)
    }
}
#[derive(Clone, Debug)]
pub struct ExtrusionPath {
    pub polyline: Polyline3,
    pub role: ExtrusionRole,
    pub mm3_per_mm: f64,
    pub width: f32,
    pub height: f32,
    pub can_reverse: bool,
    pub no_extrusion: bool,
    pub z_contoured: bool,
    pub z_diffs: Vec<f64>,
    pub overhang_degree: f64,
    pub curve_degree: i32,
    pub inset_idx: i32,
}
impl ExtrusionPath {
    pub fn reverse(&mut self) {
        self.polyline.reverse();
        self.z_diffs.reverse()
    }
    pub fn new(polyline: Polyline3, role: ExtrusionRole, mm3_per_mm: f64, width: f32, height: f32) -> Self {
        Self {
            polyline,
            role,
            mm3_per_mm,
            width,
            height,
            can_reverse: true,
            no_extrusion: false,
            z_contoured: false,
            z_diffs: vec![],
            overhang_degree: 0.,
            curve_degree: 0,
            inset_idx: -1,
        }
    }
    pub fn length(&self) -> f64 {
        self.polyline.length()
    }
    pub fn total_volume(&self, s: Scale) -> f64 {
        self.mm3_per_mm * (self.length() * s.factor())
    }
    pub fn simplify(&mut self, t: f64) {
        if !self.z_contoured {
            self.polyline.simplify(t)
        }
    }
    pub fn clipped(&self, areas: &[ExPolygon], subtract: bool) -> Vec<Self> {
        let line = self.polyline.to_polyline();
        let paths = if subtract { diff_pl(&line, areas) } else { intersection_pl(&line, areas) };
        paths.into_iter().map(|p| Self { polyline: Polyline3::from_polyline(&p, 0), ..self.clone() }).collect()
    }
    pub fn covered(&self, by_spacing: bool, epsilon: f32, s: Scale) -> Result<Vec<Polygon>, FlowError> {
        let delta = if by_spacing {
            let f = if self.role.is_bridge() {
                Flow::bridging_flow(self.width, 0.)
            } else {
                Flow::new(self.width, self.height, 0.)?
            };
            0.5 * f.scaled_spacing(s) as f32
        } else {
            s.scale((self.width / 2.).into()) as f32
        };
        Ok(offset_lines(&self.polyline.to_polyline(), delta + epsilon, Join::SQUARE, EndType::Butt, 0.))
    }
}
#[derive(Clone, Debug, Default)]
pub struct ExtrusionLoop {
    pub paths: Vec<ExtrusionPath>,
    pub loop_role: u8,
    pub print_after_infill: bool,
}
impl ExtrusionLoop {
    pub const HOLE: u8 = 1;
    pub const INTERNAL: u8 = 2;
    pub const SKIRT: u8 = 4;
    pub fn polygon(&self) -> Polygon {
        Polygon::new(
            self.paths
                .iter()
                .flat_map(|p| {
                    let pts = &p.polyline.points;
                    pts[..pts.len().saturating_sub(1)].iter().map(|p| p.xy())
                })
                .collect(),
        )
    }
    pub fn split_at_vertex(&mut self, q: Point, eps: f64) -> bool {
        for i in 0..self.paths.len() {
            let path = &self.paths[i];
            if let Some(j) = path.polyline.to_polyline().find_point(q, eps) {
                let (a, mut b) = path.polyline.split_at_index(j).unwrap();
                if self.paths.len() == 1 {
                    if a.points.len() > 1 && b.points.len() > 1 {
                        b.points.extend_from_slice(&a.points[1..]);
                        self.paths[0].polyline = b;
                    }
                } else {
                    self.paths.rotate_left(i);
                    let mut first = self.paths.remove(0);
                    if a.points.len() > 1 {
                        self.paths.push(ExtrusionPath { polyline: a, ..first.clone() });
                    }
                    if b.points.len() > 1 {
                        first.polyline = b;
                        self.paths.insert(0, first);
                    }
                }
                return true;
            }
        }
        false
    }
    pub fn has_overhang_point(&self, q: Point) -> bool {
        self.paths
            .iter()
            .find_map(|p| {
                p.polyline
                    .to_polyline()
                    .find_point(q, 0.)
                    .map(|i| p.role.is_bridge() && i > 0 && i + 1 < p.polyline.points.len())
            })
            .unwrap_or(false)
    }
    pub fn clip_end(&self, mut d: f64) -> Vec<ExtrusionPath> {
        let mut paths = self.paths.clone();
        while d > 0.
            && let Some(p) = paths.last_mut()
        {
            let len = p.length();
            if len > d {
                p.polyline.clip_end(d);
                break;
            }
            d -= len;
            paths.pop();
        }
        paths
    }
}
#[derive(Clone, Debug)]
pub struct ExtrusionEntityCollection {
    pub entities: Vec<ExtrusionEntity>,
    pub no_sort: bool,
    pub is_reverse: bool,
}
impl Default for ExtrusionEntityCollection {
    fn default() -> Self {
        Self { entities: vec![], no_sort: false, is_reverse: true }
    }
}
impl ExtrusionEntityCollection {
    pub fn flatten(&self, preserve: bool) -> Self {
        fn visit(c: &ExtrusionEntityCollection, preserve: bool, out: &mut Vec<ExtrusionEntity>) {
            if preserve && c.no_sort {
                out.push(ExtrusionEntity::Collection(c.clone()));
                return;
            }
            for e in &c.entities {
                if let ExtrusionEntity::Collection(inner) = e {
                    visit(inner, preserve, out)
                } else {
                    out.push(e.clone())
                }
            }
        }
        let mut out = Self::default();
        visit(self, preserve, &mut out.entities);
        out
    }
    pub fn items_count(&self) -> usize {
        self.entities
            .iter()
            .map(|e| match e {
                ExtrusionEntity::Collection(c) => c.items_count(),
                _ => 1,
            })
            .sum()
    }
    pub fn filter_by_role(&mut self, role: ExtrusionRole) {
        if role != ExtrusionRole::Mixed {
            self.entities.retain(|e| e.role() == role)
        }
    }
}
#[derive(Clone, Debug)]
pub enum ExtrusionEntity {
    Path(ExtrusionPath),
    MultiPath { paths: Vec<ExtrusionPath>, can_reverse: bool },
    Loop(ExtrusionLoop),
    Collection(ExtrusionEntityCollection),
}
impl ExtrusionEntity {
    pub fn paths(&self) -> &[ExtrusionPath] {
        match self {
            Self::Path(p) => std::slice::from_ref(p),
            Self::MultiPath { paths, .. } => paths,
            Self::Loop(l) => &l.paths,
            Self::Collection(_) => &[],
        }
    }
    pub fn role(&self) -> ExtrusionRole {
        if let Self::Collection(c) = self {
            c.entities.iter().fold(ExtrusionRole::None, |r, e| {
                let next = e.role();
                if r == ExtrusionRole::None || r == next { next } else { ExtrusionRole::Mixed }
            })
        } else {
            self.paths().first().map_or(ExtrusionRole::None, |p| p.role)
        }
    }
    pub fn can_reverse(&self) -> bool {
        match self {
            Self::Path(p) => p.can_reverse,
            Self::MultiPath { can_reverse, .. } => *can_reverse,
            Self::Loop(_) => false,
            Self::Collection(c) => !c.no_sort && c.is_reverse,
        }
    }
    pub fn endpoints(&self) -> Option<(Point, Point)> {
        if let Self::Collection(c) = self {
            return Some((c.entities.first()?.endpoints()?.0, c.entities.last()?.endpoints()?.1));
        }
        let first = self.paths().first()?.polyline.points.first()?.xy();
        Some((
            first,
            if matches!(self, Self::Loop(_)) { first } else { self.paths().last()?.polyline.points.last()?.xy() },
        ))
    }
    pub fn reverse(&mut self) {
        match self {
            Self::Path(p) => p.reverse(),
            Self::Collection(c) => {
                for e in &mut c.entities {
                    if !matches!(e, Self::Loop(_)) {
                        e.reverse()
                    }
                }
                c.entities.reverse()
            }
            Self::Loop(ExtrusionLoop { paths, .. }) | Self::MultiPath { paths, .. } => {
                for p in &mut *paths {
                    p.reverse()
                }
                paths.reverse()
            }
        }
    }
    pub fn total_volume(&self, s: Scale) -> f64 {
        if let Self::Collection(c) = self {
            c.entities.iter().fold(0., |a, e| a + e.total_volume(s))
        } else {
            self.paths().iter().fold(0., |a, p| a + p.total_volume(s))
        }
    }
    pub fn min_mm3_per_mm(&self) -> f64 {
        if let Self::Collection(c) = self {
            c.entities.iter().map(Self::min_mm3_per_mm).fold(f64::MAX, f64::min)
        } else {
            self.paths().iter().map(|p| p.mm3_per_mm).fold(f64::MAX, f64::min)
        }
    }
}
pub fn chain_extrusion_entities(entities: &[ExtrusionEntity], start: Option<Point>, improve: bool, s: Scale) -> Chain {
    let segments: Vec<_> = entities
        .iter()
        .map(|e| {
            let (first, last) = e.endpoints().expect("missing extrusion endpoints");
            ChainSegment { first, last, can_reverse: e.can_reverse() || matches!(e, ExtrusionEntity::Loop(_)) }
        })
        .collect();
    let mut chain = chain_segments(&segments, start, improve, s);
    // A loop is reversible during search, but changing winding would affect printing.
    for (i, r) in &mut chain {
        if matches!(entities[*i], ExtrusionEntity::Loop(_)) {
            *r = false
        }
    }
    chain
}
pub fn chain_and_reorder_extrusion_entities(
    entities: &mut Vec<ExtrusionEntity>,
    start: Option<Point>,
    improve: bool,
    s: Scale,
) {
    entities.retain(|e| e.endpoints().is_some());
    let chain = chain_extrusion_entities(entities, start, improve, s);
    let mut old: Vec<_> = entities.drain(..).map(Some).collect();
    for (i, r) in chain {
        let mut e = old[i].take().unwrap();
        if r {
            e.reverse()
        }
        entities.push(e)
    }
}
