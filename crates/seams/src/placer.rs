//! GCode/SeamPlacer.cpp. The candidate geometry stays fixed during alignment.
use crate::{
    Candidate, Mode, Paint, Perimeter,
    contour::{Contour, Resolver},
    painted,
    spline::Curve,
    visibility, wall,
};
use orca_geometry::{KDTreeIndirect, Point, Scale, Vec3f};
use orca_mesh::IndexedTriangleSet;
use orca_model::ModelVolumeType;
use orca_slicer::print::{PrintObject, PrintSettings, Result};
use orca_toolpath::{ExtrusionLoop, FlowRole};
use rayon::prelude::*;

#[derive(Clone, Debug)]
pub struct Seam {
    pub points: Vec<Candidate>,
    pub width: f32,
    pub hole: Option<bool>,
    pub exact_green: bool,
    pub exact_red: bool,
    pub index: usize,
    pub position: Vec3f,
    pub finalized: bool,
    pub unsupported: Vec<f32>,
    pub precise: Option<usize>,
}
impl Seam {
    fn perimeter(&self) -> Perimeter<'_> {
        Perimeter {
            points: &self.points,
            width: self.width,
            exact_enforced_ends: self.exact_green,
            exact_blocked_ends: self.exact_red,
        }
    }
}
pub struct Placer {
    /// Indexed by volume in the model object.
    pub modifier_usage: std::collections::BTreeMap<usize, crate::precise::Usage>,
    pub layers: Vec<Vec<Seam>>,
    mode: Mode,
    scale: Scale,
    stagger: bool,
}
#[derive(Clone, Copy)]
struct Key {
    l: usize,
    w: usize,
    i: usize,
}
type Layers = [Vec<Seam>];
impl Key {
    fn wall(self, layers: &Layers) -> &Seam {
        &layers[self.l][self.w]
    }
    fn point(self, layers: &Layers) -> Candidate {
        self.wall(layers).points[self.i]
    }
    fn seed(self, layers: &Layers) -> Self {
        Self { i: self.wall(layers).index, ..self }
    }
}
fn delta(a: Vec3f, b: Vec3f) -> Vec3f {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Vec3f, b: Vec3f) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
/// Eigen adds the squares of a float triple as `x + (y + z)`, unlike its dot product.
fn squared(a: Vec3f) -> f32 {
    a[0] * a[0] + (a[1] * a[1] + a[2] * a[2])
}
fn norm(a: Vec3f) -> f32 {
    squared(a).sqrt()
}
fn unit(a: Vec3f) -> Vec3f {
    let l = norm(a);
    if l > 0. { a.map(|v| v / l) } else { a }
}
fn distance(a: Vec3f, b: Vec3f) -> f32 {
    squared(delta(a, b))
}
fn keys(l: usize, layer: &[Seam]) -> Vec<Key> {
    layer.iter().enumerate().flat_map(|(w, s)| (0..s.points.len()).map(move |i| Key { l, w, i })).collect()
}
/// A wall after the modifiers, before its points are measured.
struct Prepared {
    wall: wall::Wall,
    width: f32,
    nozzle: f32,
    reversed: bool,
    strong: Option<Point>,
    weak: Vec<crate::paint::Segment>,
    whole_blocker: Option<usize>,
}
impl Prepared {
    /// Also returns the blocker that covers the whole wall.
    fn seam(self, paint: &painted::Index<'_>, z: f32, scale: Scale) -> (Option<Seam>, Option<usize>) {
        let modified = self.strong.is_some() || !self.weak.is_empty();
        let (mut points, exact_green, exact_red, middles) =
            paint.process(self.wall.polygon, z, self.nozzle, self.width, scale, modified);
        if self.reversed {
            for p in &mut points {
                if p.angle != 0. {
                    p.angle = -p.angle
                }
            }
        }
        let mut blocker = None;
        if !self.weak.is_empty() {
            crate::paint::apply_weak(&mut points, &self.weak, scale);
            blocker = self.whole_blocker.filter(|_| points.iter().all(|p| p.paint == Paint::Blocked));
        }
        crate::paint::mark_center(&mut points, &middles);
        let precise = self.strong.and_then(|q| crate::paint::apply_strong(&mut points, q, scale));
        let seam = (!points.is_empty()).then_some(Seam {
            points,
            width: self.width,
            hole: self.wall.hole,
            exact_green,
            exact_red,
            index: 0,
            position: [0.; 3],
            finalized: false,
            unsupported: vec![],
            precise,
        });
        (seam, blocker)
    }
}
impl Placer {
    pub fn new(o: &PrintObject, settings: &PrintSettings) -> Result<Self> {
        Self::with_cancel(o, settings, &mut || Ok(()))
    }
    pub fn with_cancel(
        o: &PrintObject,
        settings: &PrintSettings,
        check: &mut impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        check()?;
        use orca_config::enums::SeamPosition::*;
        let mode = match o.config.seam_position {
            Nearest => Mode::Nearest,
            Aligned => Mode::Aligned,
            AlignedBack => Mode::AlignedBack,
            Rear => Mode::Rear,
            Random => Mode::Random,
        };
        let scale = settings.scale;
        let painted = painted::Facets::new(o, scale);
        let paint = painted.index();
        let mut modifiers = crate::precise::Modifiers::new(o, scale);
        let precise = modifiers.active();
        let walls: Vec<_> = o.layers.par_iter().map(|layer| wall::extract(layer, precise)).collect();
        // Modifiers count what they touch, so the layers pass them in order.
        let mut prepared = Vec::with_capacity(walls.len());
        for (l, (layer, walls)) in o.layers.iter().zip(walls).enumerate() {
            check()?;
            let mut out = Vec::with_capacity(walls.len());
            for mut w in walls {
                let (width, nozzle) = if let Some(r) = w.region {
                    let flow = o.flow(settings, layer, r, FlowRole::ExternalPerimeter)?;
                    (flow.width, flow.nozzle_diameter)
                } else {
                    (0., 0.5)
                };
                let reversed = w.polygon.set_counter_clockwise(true);
                let (strong, weak) = modifiers.apply(l, &mut w.polygon, scale);
                out.push(Prepared {
                    wall: w,
                    width,
                    nozzle,
                    reversed,
                    strong,
                    weak,
                    whole_blocker: modifiers.whole_blocker,
                })
            }
            prepared.push(out)
        }
        let measured: Vec<_> = prepared
            .into_par_iter()
            .enumerate()
            .map(|(l, walls)| {
                let layer = &o.layers[l];
                let mut blocked = vec![];
                let mut seams = vec![];
                for w in walls {
                    let (seam, blocker) = w.seam(&paint, layer.slice_z as f32, scale);
                    seams.extend(seam);
                    blocked.extend(blocker);
                }
                wall::measure(&mut seams, layer, l.checked_sub(1).map(|i| &o.layers[i]), scale);
                (seams, blocked)
            })
            .collect();
        let mut layers = Vec::with_capacity(measured.len());
        for (seams, blocked) in measured {
            for id in blocked {
                modifiers.usage.get_mut(&id).unwrap().fully_blocked = true;
            }
            layers.push(seams)
        }
        check()?;
        if matches!(mode, Mode::Nearest | Mode::Aligned | Mode::AlignedBack) {
            let mut mesh = IndexedTriangleSet::default();
            let mut negative = IndexedTriangleSet::default();
            for v in &o.model.volumes {
                let dst = match v.kind {
                    ModelVolumeType::ModelPart => &mut mesh,
                    ModelVolumeType::NegativeVolume => &mut negative,
                    _ => continue,
                };
                let mut part = (*v.mesh).clone();
                part.transform(v.transform, true);
                dst.merge(&part);
            }
            check()?;
            visibility::collapse(&mut mesh, 16000);
            visibility::collapse(&mut negative, 16000);
            let split = mesh.indices().len();
            mesh.merge(&negative);
            mesh.transform(o.trafo_sliced(scale), true);
            check()?;
            if let Some(samples) =
                visibility::sample(mesh.vertices(), mesh.indices(), split, mode, visibility::SAMPLE_COUNT)
            {
                check()?;
                samples.apply(layers.par_iter_mut().flatten_iter().flat_map_iter(|s| &mut s.points))
            }
        }
        layers.par_iter_mut().flatten_iter().for_each(|s| {
            if mode == Mode::Nearest {
                s.position = s.points[0].position;
                return;
            }
            (s.index, s.position) = s.perimeter().pick(mode, [0.; 2]).unwrap();
            s.finalized = mode == Mode::Random;
        });
        let mut result =
            Self { modifier_usage: modifiers.usage, layers, mode, scale, stagger: o.config.staggered_inner_seams };
        if !matches!(mode, Mode::Nearest | Mode::Random) {
            result.align(settings.config.nozzle_diameter.iter().copied().fold(0., f64::max), check)?;
        }
        for s in result.layers.iter_mut().flatten() {
            if let Some(i) = s.precise {
                s.index = i;
                s.position = s.points[i].position
            }
        }
        Ok(result)
    }
    pub fn place(&self, l: usize, path: &mut ExtrusionLoop, last: Point) -> Option<f32> {
        let layer = &self.layers[l];
        let ids = keys(l, layer);
        let pos: Vec<_> = ids.iter().map(|k| k.point(&self.layers).position.map(f64::from)).collect();
        let tree = KDTreeIndirect::new(&pos);
        let mut wall = None;
        let xy = |p: Point| [self.scale.unscaled_f32(p.x), self.scale.unscaled_f32(p.y)];
        for p in path.paths.iter().flat_map(|p| &p.polyline.points) {
            let [x, y] = xy(p.xy());
            let idx = tree.closest::<1>([x.into(), y.into(), pos.first()?[2]], |_| true)[0]?;
            let w = ids[idx].w;
            if wall == Some(w) {
                break;
            }
            wall = Some(w)
        }
        let s = &layer[wall?];
        let per = s.perimeter();
        let (index, position) = if !s.finalized && self.mode == Mode::Nearest {
            per.pick(self.mode, xy(last))?
        } else {
            (s.index, s.position)
        };
        per.split(path, index, position, self.stagger, self.scale).then_some(s.unsupported[index])
    }
    fn align(&mut self, nozzle: f64, check: &mut impl FnMut() -> Result<()>) -> Result<()> {
        let contours = self
            .layers
            .iter()
            .map(|layer| {
                layer
                    .iter()
                    .map(|s| Contour {
                        points: s.points.iter().map(|a| [a.position[0].into(), a.position[1].into()]).collect(),
                        hole: s.hole.unwrap_or(false),
                        reliable: s.hole.is_some(),
                        width: s.width.into(),
                        nozzle,
                    })
                    .collect()
            })
            .collect();
        let mut resolver = Resolver::new(contours, Default::default());
        let ids: Vec<_> = self.layers.iter().enumerate().map(|(l, v)| keys(l, v)).collect();
        let pos: Vec<Vec<_>> =
            ids.iter().map(|v| v.iter().map(|k| k.point(&self.layers).position.map(f64::from)).collect()).collect();
        let trees: Vec<_> = pos.iter().map(|p| KDTreeIndirect::new(p)).collect();
        let mut seeds: Vec<_> = ids.iter().flatten().copied().filter(|k| k.i == k.wall(&self.layers).index).collect();
        let better = |a: Key, b: Key| {
            a.point(&self.layers).compare(b.point(&self.layers), self.mode, a.wall(&self.layers).width, Some([0.; 2]))
        };
        seeds.sort_by(|&a, &b| {
            if better(a, b) {
                std::cmp::Ordering::Less
            } else if better(b, a) {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        });
        for seed in seeds {
            check()?;
            while !seed.wall(&self.layers).finalized {
                let mut chain = |start: Key| {
                    let mut run = vec![start];
                    let r = 4. * start.wall(&self.layers).width;
                    for direction in [1isize, -1] {
                        let mut prev = start;
                        loop {
                            let l = prev.l.wrapping_add_signed(direction);
                            if l >= ids.len() || ids[l].is_empty() {
                                break;
                            }
                            let mut p = prev.point(&self.layers).position;
                            p[2] = pos[l][0][2] as f32;
                            let allowed = resolver.resolve(prev.l, prev.w, prev.i, direction, r.into()).contours;
                            let mut nearby = trees[l]
                                .nearby(p.map(f64::from), r.into())
                                .into_iter()
                                .map(|i| ids[l][i])
                                .filter(|k| {
                                    !k.wall(&self.layers).finalized && (allowed.is_empty() || allowed.contains(&k.w))
                                });
                            let Some(mut best) = nearby.next() else { break };
                            let mut near = best;
                            for k in nearby {
                                let q = k.point(&self.layers);
                                if q.compare(
                                    best.point(&self.layers),
                                    self.mode,
                                    k.wall(&self.layers).width,
                                    Some([p[0], p[1]]),
                                ) {
                                    best = k
                                }
                                if distance(q.position, p) < distance(near.point(&self.layers).position, p) {
                                    near = k
                                }
                            }
                            let other = near.seed(&self.layers);
                            let q = other.point(&self.layers);
                            if q.central && distance(q.position, p) < (3. * r) * (3. * r) {
                                prev = other
                            } else if let Some(k) = [near, best].into_iter().find(|k| {
                                k.point(&self.layers).not_much_worse(q, self.mode, k.wall(&self.layers).width)
                            }) {
                                prev = k
                            } else {
                                break;
                            }
                            run.push(prev)
                        }
                    }
                    run
                };
                let mut run = chain(seed);
                let step = 1 + run.len() / 20;
                let mut j = 0;
                while j < run.len() {
                    let other = chain(run[j].seed(&self.layers));
                    if other.len() > run.len() {
                        run = other
                    }
                    j += step
                }
                if run.len() < 6 {
                    break;
                }
                run.sort_by_key(|k| k.l);
                self.fit(&run, nozzle as f32);
            }
        }
        Ok(())
    }
    fn fit(&mut self, run: &[Key], nozzle: f32) {
        let pts: Vec<_> = run.iter().map(|k| k.point(&self.layers).position).collect();
        let mut weights = vec![];
        let mut len = 0.;
        for (i, k) in run.iter().enumerate() {
            let p = k.point(&self.layers);
            let a = p.angle;
            let d = delta(pts[i], pts[i.saturating_sub(1)]);
            let turn = if i > 0 && i + 1 < run.len() {
                dot(unit(d), unit(delta(pts[i + 1], pts[i]))).acos().abs()
            } else {
                0.
            };
            let enforced = p.paint == Paint::Enforced;
            weights.push(1. / (0.1 + (crate::gauss(a, 3.) + 1. / (2. + (-a).exp()))) + if enforced { 3. } else { 0. });
            len += if !enforced && turn > 2. * a.abs() { -0.8 } else { 1. } * norm(d);
        }
        if self.mode == Mode::Rear {
            len *= 0.3
        }
        let curve = Curve::fit(&pts, &weights, ((len / 4.) as usize).max(1));
        for &k in run {
            let s = &mut self.layers[k.l][k.w];
            let c = s.points[k.i];
            let a = c.angle.abs();
            let mut t = (a / (55. * std::f32::consts::PI / 180.)).powf(3.).min(1.);
            let mut p = c.position;
            if t < 1. {
                let per = s.perimeter();
                if c.paint == Paint::Enforced {
                    let mut r = s.width.max(nozzle);
                    if r <= 0. {
                        r = 0.5
                    }
                    t = t.max(0.4 * per.corner_influence(k.i, r, 2. * r));
                }
                let fit = curve.at(p[2]);
                p = per.place_on_loop(k.i, std::array::from_fn(|j| t * p[j] + (1. - t) * fit[j]));
            }
            s.index = k.i;
            s.position = p;
            s.finalized = true;
        }
    }
}
