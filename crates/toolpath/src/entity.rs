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
        if !self.z_contoured && self.z_diffs.is_empty() {
            self.polyline.simplify(t)
        }
    }
    /// Arc fitting belongs to Polyline3. Contoured paths must keep their original samples.
    pub fn simplify_by_fitting_arc(&mut self, tolerance: f64, fit: impl FnOnce(&mut Polyline3, f64)) {
        if !self.z_contoured && self.z_diffs.is_empty() {
            fit(&mut self.polyline, tolerance)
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
#[derive(Clone, Debug)]
pub struct ExtrusionLoop {
    pub inset_idx: i32,
    pub paths: Vec<ExtrusionPath>,
    pub loop_role: u8,
    pub print_after_infill: bool,
}
impl Default for ExtrusionLoop {
    fn default() -> Self {
        Self { inset_idx: -1, paths: vec![], loop_role: 0, print_after_infill: false }
    }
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
                        b.append(a);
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
    pub inset_idx: i32,
    pub entities: Vec<ExtrusionEntity>,
    pub no_sort: bool,
    pub is_reverse: bool,
}
impl Default for ExtrusionEntityCollection {
    fn default() -> Self {
        Self { inset_idx: -1, entities: vec![], no_sort: false, is_reverse: true }
    }
}
impl ExtrusionEntityCollection {
    /// The role that all entities share, or `Mixed`.
    pub fn role(&self) -> ExtrusionRole {
        self.entities.iter().fold(ExtrusionRole::None, |r, e| {
            let next = e.role();
            if r == ExtrusionRole::None || r == next { next } else { ExtrusionRole::Mixed }
        })
    }
    pub fn has_perimeters(&self) -> bool {
        self.entities.iter().any(|e| e.role().is_perimeter())
    }
    pub fn has_infill(&self) -> bool {
        self.entities.iter().any(|e| e.role().is_infill())
    }
    pub fn has_solid_infill(&self) -> bool {
        self.entities.iter().any(|e| e.role().is_solid_infill())
    }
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
    MultiPath { paths: Vec<ExtrusionPath>, can_reverse: bool, inset_idx: i32 },
    Loop(ExtrusionLoop),
    Collection(ExtrusionEntityCollection),
}
impl ExtrusionEntity {
    pub fn is_inner_wall(&self) -> bool {
        let inset = match self {
            Self::Path(p) => p.inset_idx,
            Self::Loop(l) => l.inset_idx,
            Self::MultiPath { inset_idx, .. } => *inset_idx,
            Self::Collection(c) => c.inset_idx,
        };
        if inset >= 0 { inset > 0 } else { self.role() == ExtrusionRole::Perimeter }
    }
    pub fn prevent_reversal(&mut self) {
        match self {
            Self::Path(p) => p.can_reverse = false,
            Self::Loop(_) => {}
            Self::MultiPath { can_reverse, .. } => *can_reverse = false,
            Self::Collection(c) => c.is_reverse = false,
        }
    }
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
            c.role()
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
pub fn chain_extrusion_entities<E: std::borrow::Borrow<ExtrusionEntity>>(
    entities: &[E],
    start: Option<Point>,
    improve: bool,
    s: Scale,
) -> Chain {
    let segments: Vec<_> = entities
        .iter()
        .map(|e| {
            let e = e.borrow();
            let (first, last) = e.endpoints().expect("missing extrusion endpoints");
            ChainSegment { first, last, can_reverse: e.can_reverse() || matches!(e, ExtrusionEntity::Loop(_)) }
        })
        .collect();
    let mut chain = chain_segments(&segments, start, improve, s);
    // A loop is reversible during search, but changing winding would affect printing.
    for (i, r) in &mut chain {
        if matches!(entities[*i].borrow(), ExtrusionEntity::Loop(_)) {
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
    let chain = chain_extrusion_entities::<ExtrusionEntity>(entities, start, improve, s);
    let mut old: Vec<_> = entities.drain(..).map(Some).collect();
    for (i, r) in chain {
        let mut e = old[i].take().unwrap();
        if r {
            e.reverse()
        }
        entities.push(e)
    }
}

impl ExtrusionRole {
    const NAMES: [(Self, &'static str); 20] = [
        (Self::None, "Undefined"),
        (Self::Perimeter, "Inner wall"),
        (Self::ExternalPerimeter, "Outer wall"),
        (Self::OverhangPerimeter, "Overhang wall"),
        (Self::InternalInfill, "Sparse infill"),
        (Self::SolidInfill, "Internal solid infill"),
        (Self::TopSolidInfill, "Top surface"),
        (Self::BottomSurface, "Bottom surface"),
        (Self::Ironing, "Ironing"),
        (Self::BridgeInfill, "Bridge"),
        (Self::InternalBridgeInfill, "Internal Bridge"),
        (Self::GapFill, "Gap infill"),
        (Self::Skirt, "Skirt"),
        (Self::Brim, "Brim"),
        (Self::SupportMaterial, "Support"),
        (Self::SupportMaterialInterface, "Support interface"),
        (Self::SupportTransition, "Support transition"),
        (Self::WipeTower, "Prime tower"),
        (Self::Custom, "Custom"),
        (Self::Mixed, "Multiple"),
    ];
    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize].1
    }
    pub fn from_name(name: &str) -> Self {
        Self::NAMES.iter().find(|p| p.1 == name).map_or(Self::None, |p| p.0)
    }
}

impl ExtrusionEntity {
    pub fn length(&self) -> Option<f64> {
        (!matches!(self, Self::Collection(_))).then(|| self.paths().iter().fold(0., |a, p| a + p.length()))
    }
    pub fn as_polyline(&self) -> Option<Polyline> {
        match self {
            Self::Collection(_) => None,
            Self::Path(p) => Some(p.polyline.to_polyline()),
            Self::Loop(l) => {
                Some(if self.length()? <= 0. { Polyline::default() } else { l.polygon().split_at_index(0)? })
            }
            Self::MultiPath { paths, .. } => Some(Polyline::new(
                paths
                    .iter()
                    .enumerate()
                    .flat_map(|(i, p)| p.polyline.points.iter().skip(usize::from(i > 0)).map(|p| p.xy()))
                    .collect(),
            )),
        }
    }
    pub fn collect_polylines(&self, out: &mut Vec<Polyline>) {
        if let Self::Collection(c) = self {
            for e in &c.entities {
                e.collect_polylines(out)
            }
        } else if let Some(p) = self.as_polyline()
            && !p.points.is_empty()
        {
            out.push(p)
        }
    }
    pub fn collect_points(&self, out: &mut Vec<Point>) {
        if let Self::Collection(c) = self {
            for e in &c.entities {
                e.collect_points(out)
            }
        } else {
            for p in self.paths() {
                out.extend(p.polyline.points.iter().map(|p| p.xy()))
            }
        }
    }
    pub fn covered(&self, by_spacing: bool, epsilon: f32, s: Scale) -> Result<Vec<Polygon>, FlowError> {
        let mut out = vec![];
        if let Self::Collection(c) = self {
            for e in &c.entities {
                out.extend(e.covered(by_spacing, epsilon, s)?)
            }
        } else {
            for p in self.paths() {
                out.extend(p.covered(by_spacing, epsilon, s)?)
            }
        }
        Ok(out)
    }
}

impl ExtrusionEntityCollection {
    pub fn chained_path_from(&self, start: Point, role: ExtrusionRole, s: Scale) -> Self {
        if self.no_sort {
            return self.clone();
        }
        let mut out = Self {
            entities: self
                .entities
                .iter()
                .filter(|e| role == ExtrusionRole::Mixed || role == e.role())
                .cloned()
                .collect(),
            ..Default::default()
        };
        chain_and_reorder_extrusion_entities(&mut out.entities, Some(start), false, s);
        out
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ExtrusionAttributes {
    pub role: ExtrusionRole,
    pub mm3_per_mm: f64,
    pub width: f32,
    pub height: f32,
}
impl ExtrusionAttributes {
    pub fn path(self, line: &Polyline) -> ExtrusionPath {
        ExtrusionPath::new(Polyline3::from_polyline(line, 0), self.role, self.mm3_per_mm, self.width, self.height)
    }
    pub fn append_paths(self, out: &mut Vec<ExtrusionEntity>, lines: &[Polyline], can_reverse: bool) {
        for l in lines.iter().filter(|p| p.is_valid()) {
            let mut p = self.path(l);
            p.can_reverse = can_reverse;
            out.push(ExtrusionEntity::Path(p))
        }
    }
    pub fn append_loops_and_paths(self, out: &mut Vec<ExtrusionEntity>, lines: &[Polyline]) {
        for l in lines.iter().filter(|p| p.is_valid()) {
            let p = self.path(l);
            out.push(if l.points.first() == l.points.last() {
                ExtrusionEntity::Loop(ExtrusionLoop { paths: vec![p], ..Default::default() })
            } else {
                ExtrusionEntity::Path(p)
            })
        }
    }
    pub fn append_loops(self, out: &mut Vec<ExtrusionEntity>, rings: &[Polygon]) {
        for ring in rings.iter().filter(|p| p.is_valid()) {
            self.append_loops_and_paths(out, &[ring.split_at_index(0).unwrap()])
        }
    }
    pub fn append_paths_with_wipe(self, out: &mut Vec<ExtrusionEntity>, lines: &[Polyline], scale: Scale) {
        let mut paths = vec![];
        let mut last: Option<Point> = None;
        for l in lines.iter().filter(|p| p.is_valid()) {
            if let Some(a) = last {
                let b = l.points[0];
                if a.distance_to(b) <= (3 * scale.scaled_f32(self.width)) as f64 {
                    let mut wipe = self.path(&Polyline::new(vec![a, b]));
                    wipe.no_extrusion = true;
                    paths.push(wipe);
                } else {
                    out.push(ExtrusionEntity::MultiPath {
                        paths: std::mem::take(&mut paths),
                        can_reverse: true,
                        inset_idx: -1,
                    })
                }
            }
            paths.push(self.path(l));
            last = l.points.last().copied()
        }
        if !paths.is_empty() {
            out.push(ExtrusionEntity::MultiPath { paths, can_reverse: true, inset_idx: -1 })
        }
    }
}

pub fn chain_extrusion_paths(paths: &[ExtrusionPath], start: Option<Point>, s: Scale) -> Chain {
    let segments: Vec<_> = paths
        .iter()
        .map(|p| ChainSegment {
            first: p.polyline.points[0].xy(),
            last: p.polyline.points.last().unwrap().xy(),
            can_reverse: true,
        })
        .collect();
    chain_segments(&segments, start, false, s)
}
pub fn chain_and_reorder_extrusion_paths(paths: &mut Vec<ExtrusionPath>, start: Option<Point>, s: Scale) {
    let order = chain_extrusion_paths(paths, start, s);
    let mut old: Vec<_> = paths.drain(..).map(Some).collect();
    for (i, reverse) in order {
        let mut p = old[i].take().unwrap();
        if reverse {
            p.reverse()
        }
        paths.push(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wall_indices_and_reversal_are_entity_local() {
        let mut p = ExtrusionPath::new(Polyline3::default(), ExtrusionRole::Perimeter, 0.1, 0.4, 0.2);
        assert!(ExtrusionEntity::Path(p.clone()).is_inner_wall());
        p.role = ExtrusionRole::OverhangPerimeter;
        let mut outer =
            ExtrusionEntity::Loop(ExtrusionLoop { paths: vec![p.clone()], inset_idx: 0, ..Default::default() });
        let mut inner = ExtrusionEntity::MultiPath { paths: vec![p], can_reverse: true, inset_idx: 1 };
        assert!(!outer.is_inner_wall() && inner.is_inner_wall());
        outer.prevent_reversal();
        inner.prevent_reversal();
        assert!(!outer.can_reverse() && !inner.can_reverse() && inner.paths()[0].can_reverse);
        let c = ExtrusionEntityCollection { entities: vec![outer, inner], ..Default::default() };
        assert!(c.has_perimeters() && !c.has_infill() && !c.has_solid_infill());
    }
    #[test]
    fn contoured_paths_keep_their_samples() {
        let mut p = ExtrusionPath::new(Polyline3::default(), ExtrusionRole::Perimeter, 0.1, 0.4, 0.2);
        p.simplify_by_fitting_arc(1., |line, _| line.points.push(Point3::new(1, 2, 3)));
        p.z_contoured = true;
        p.simplify_by_fitting_arc(1., |_, _| panic!("contoured path reached the arc fitter"));
        assert_eq!(p.polyline.points, [Point3::new(1, 2, 3)]);
    }
}
