//! The belt footprint is the union of the strips touching the floor on successive layers.
//! Offsets are measured on the flattened belt, clipping and extrusion in slicing coordinates.
use orca_config::enums::BrimType::*;
use orca_geometry::*;
use orca_slicer::{
    print::{Print, Result},
    slicing::BeltAxis,
};
use orca_toolpath::{ExtrusionEntity, ExtrusionPath, ExtrusionRole, Flow, FlowRole};

struct Frame {
    x: bool,
    shear: f64,
    shift: f64,
    offset: f64,
    scale: Scale,
}
impl Frame {
    fn u(&self, p: Point) -> Coord {
        if self.x { p.x } else { p.y }
    }
    fn v(&self, p: Point) -> Coord {
        if self.x { p.y } else { p.x }
    }
    fn point(&self, u: Coord, v: Coord) -> Point {
        if self.x { Point::new(u, v) } else { Point::new(v, u) }
    }
    fn cutoff(&self, z: f64) -> f64 {
        (z - self.shift - self.offset) / self.shear
    }
    fn stretch(&self) -> f64 {
        (1. + self.shear * self.shear).sqrt()
    }
    fn rescale(&self, polys: &mut [ExPolygon], factor: f64) {
        for p in polys.iter_mut().flat_map(ExPolygon::contours_mut).flat_map(|p| &mut p.points) {
            *p = self.point((self.u(*p) as f64 * factor).round() as Coord, self.v(*p));
        }
    }
    fn strip(&self, src: &[ExPolygon], a: f64, b: f64) -> Vec<ExPolygon> {
        let mut bb = src.extents();
        bb.offset(self.scale.scale(1.));
        let lo = self.scale.scaled(a.min(b)).max(self.u(bb.min));
        let hi = self.scale.scaled(a.max(b)).min(self.u(bb.max));
        if hi <= lo {
            return vec![];
        }
        let band = BoundingBox::new(self.point(lo, self.v(bb.min)), self.point(hi, self.v(bb.max))).polygon();
        intersection_ex(src, &[band][..])
    }
    /// What is left of `region` at and downhill of the cut.
    fn leading_edge(&self, region: &[ExPolygon], cut: f64) -> Vec<ExPolygon> {
        let mut bb = region.extents();
        bb.offset(self.scale.scale(1.));
        self.strip(region, cut, self.scale.unscaled(self.u(if self.shear > 0. { bb.min } else { bb.max })))
    }
    fn region(&self, mut footprint: Vec<ExPolygon>, brim: &Brim) -> Vec<ExPolygon> {
        let &Brim { outer, inner: inner_ring, width, gap, leading, lateral } = brim;
        let s = self.scale;
        let join = Join::new(JoinType::Round, s.scale(0.0125));
        self.rescale(&mut footprint, self.stretch());
        let mut out = vec![];
        if outer {
            let contours: Vec<_> = footprint.iter().map(|p| p.contour.clone()).collect();
            let inner = offset_ex(&contours, gap as f32, join);
            let envelope = if width > 0 { closing_ex(&inner, width as f32, width as f32, Join::MITER) } else { inner };
            let mut base = envelope.clone();
            if leading > 0 {
                let t = self.point(if self.shear > 0. { -leading } else { leading }, 0);
                base = union_ex_pair(&base, &sweep(&envelope, t));
            }
            if lateral > 0 {
                let t = self.point(0, lateral);
                let widened = union_ex_pair(&sweep(&base, t), &sweep(&base, -t));
                base = union_ex_with(&base, &widened);
            }
            out = diff_ex(&offset_ex(&base, width as f32, join), &envelope);
        }
        if inner_ring {
            let mut holes: Vec<_> = footprint.into_iter().flat_map(|p| p.holes).collect();
            for p in &mut holes {
                p.points.reverse();
            }
            let inside = offset_ex(&holes, -((width + gap) as f32), Join::MITER);
            let outside = offset_ex(&holes, -(gap as f32), Join::MITER);
            out.extend(intersection_ex(&diff_ex(&outside, &inside), &holes));
        }
        let mut region = union_ex(&out);
        self.rescale(&mut region, 1. / self.stretch());
        region
    }
}
/// Scaled brim dimensions, on the flattened belt.
struct Brim {
    outer: bool,
    inner: bool,
    width: Coord,
    gap: Coord,
    leading: Coord,
    lateral: Coord,
}
/// The first position at or after `from` on the lattice of `pitch` through `anchor`.
fn lattice(from: Coord, pitch: Coord, anchor: Coord) -> Coord {
    from + (anchor - from).rem_euclid(pitch)
}
fn sweep(src: &[ExPolygon], t: Point) -> Vec<ExPolygon> {
    let mut quads = vec![];
    for e in src.iter().flat_map(ExPolygon::contours).flat_map(|p| p.lines()) {
        if e.a == e.b {
            continue;
        }
        let mut q = Polygon::new(vec![e.a, e.b, e.b + t, e.a + t]);
        q.set_counter_clockwise(true);
        quads.push(q);
    }
    let mut shifted = src.to_vec();
    for p in &mut shifted {
        p.translate(t);
    }
    union_ex_with(&union_ex_pair(src, &shifted), &quads)
}
fn obstacles(print: &Print, index: usize, z: f64, tol: f64, bb: BoundingBox) -> Result<Vec<Polygon>> {
    let mut out = vec![];
    for (i, o) in print.objects.iter().enumerate() {
        for inst in &o.instances {
            let delta = inst.shift - print.objects[index].instances[0].shift;
            let at = o.layers.partition_point(|l| l.print_z < z - tol);
            if let Some(l) = o.layers.get(at).filter(|l| l.print_z <= z + tol) {
                let mut bounds = l.lslices.extents();
                bounds.translate(delta);
                if bb.overlap(bounds) {
                    for mut p in l.lslices.iter().flat_map(ExPolygon::contours).cloned() {
                        p.translate(delta);
                        out.push(p);
                    }
                }
            }
            if i == index
                && let Some(l) = o.support_layers.iter().find(|l| (l.print_z - z).abs() <= tol)
            {
                for e in &l.fills.entities {
                    out.extend(e.covered(true, 0., print.settings.scale)?);
                }
            }
        }
    }
    Ok(if out.len() > 1 { union(&out) } else { out })
}

pub(crate) fn generate(print: &mut Print, index: usize) -> Result<()> {
    print.objects[index].belt_prologue.clear();
    let o = &print.objects[index];
    let c = &o.config;
    let config = &print.settings.config;
    let shear = o.slicing.belt_floor_shear_factor;
    if shear.abs() < EPSILON
        || !(1.0..=85.).contains(&config.belt_slice_rotation_angle.abs())
        || c.belt_purge_tower_object
        || c.brim_type == NoBrim
        || o.has_raft()
    {
        return Ok(());
    }
    let s = print.settings.scale;
    let f = Frame {
        x: o.slicing.belt_floor_from_axis == BeltAxis::X,
        shear,
        shift: o.slicing.belt_floor_z_shift,
        offset: config.belt_support_floor_offset,
        scale: s,
    };
    let mut footprint = vec![];
    let mut first = None;
    let mut widths = vec![0f64; o.layers.len()];
    for (i, l) in o.layers.iter().enumerate().filter(|(_, l)| !l.lslices.is_empty()) {
        let (a, b) = (f.cutoff(l.print_z - l.height), f.cutoff(l.print_z));
        let strip = f.strip(&l.lslices, a, b);
        if strip.is_empty() {
            continue;
        }
        first.get_or_insert(b);
        footprint.extend(strip);
        for (lr, r) in l.regions.iter().zip(&o.regions.all) {
            if lr.slices.surfaces.iter().any(|p| !f.strip(std::slice::from_ref(&p.expolygon), a, b).is_empty()) {
                let w = f64::from(r.flow(&print.settings, c, FlowRole::ExternalPerimeter, l.height, l.id == 0)?.width);
                widths[i] = if widths[i] > 0. { widths[i].min(w) } else { w };
            }
        }
    }
    let footprint = union_ex(&footprint);
    let Some(first) = first.filter(|_| !footprint.is_empty()) else { return Ok(()) };
    let flow = crate::plate::brim_flow(print)?;
    let spacing = flow.scaled_spacing(s);
    let bounds = footprint.extents();
    let anchor = f.u(if shear > 0. { bounds.min } else { bounds.max });
    let line = s.unscaled(spacing);
    let brim = Brim {
        outer: c.brim_type != InnerOnly,
        inner: matches!(c.brim_type, InnerOnly | OuterAndInner),
        width: s.scaled((c.brim_width / line / 2.).floor() * line * 2.),
        gap: s.scaled(c.brim_object_gap),
        leading: s.scaled(c.leading_brim_length),
        lateral: s.scaled(c.extra_brim_width),
    };
    let mut region = f.region(footprint, &brim);
    if region.is_empty() {
        return Ok(());
    }
    if c.brim_type == LeadingEdgeOnly {
        region = f.leading_edge(&region, first);
    }
    if region.is_empty() {
        return Ok(());
    }
    let bb = region.extents();
    let pitch = ((spacing as f64 * (1. / f.stretch())) as Coord).max(1);
    let plane = s.unscaled(pitch) * f.stretch();
    let comp = if config.filament_diameter.len() > 1 && o.is_mm_painted() { 0. } else { c.xy_contour_compensation };
    let mut width = widths.iter().copied().find(|&w| w > 0.).unwrap_or_default();
    let band_paths = |z: f64, h: f64, width: f64| -> Result<Vec<ExtrusionEntity>> {
        let mut paths = vec![];
        let (a, b) = (f.cutoff(z - h), f.cutoff(z));
        let band = (b - a).abs() * f.stretch();
        let wall = (0.5 * h + (0.5 * width - comp) * shear.abs()).max(0.1 * h);
        let single = band <= 1.5 * plane + EPSILON;
        let mut u = if single { s.scaled(f.cutoff(z - wall)) } else { lattice(s.scaled(a.min(b)), pitch, anchor) };
        let mut prev: Option<Coord> = None;
        while single || u < s.scaled(a.max(b)) {
            let mut pos = u;
            let mut clearance = wall;
            if !single {
                let gap = (z - (shear * s.unscaled(u) + f.offset + f.shift)).min(h);
                if gap < wall {
                    pos = s.scaled(f.cutoff(z - wall));
                } else {
                    clearance = gap;
                }
                u += pitch;
            }
            if prev.is_some_and(|p| (p - pos).abs() < pitch / 2) {
                continue;
            }
            prev = Some(pos);
            let margin = s.scaled_epsilon() as Coord + 1;
            let line = Polyline::new(vec![f.point(pos, f.v(bb.min) - margin), f.point(pos, f.v(bb.max) + margin)]);
            let mut pieces = intersection_pl(&line, &region);
            if !pieces.is_empty() {
                let blocked = obstacles(print, index, z, 0.5 * h, bb)?;
                if !blocked.is_empty() {
                    pieces = diff_pl(&pieces, &blocked);
                }
                let height = clearance as f32;
                let w = Flow::rounded_rectangle_extrusion_width_from_spacing(
                    if single { band } else { plane } as f32,
                    height,
                );
                let flow = Flow::new(w, height, flow.nozzle_diameter)?;
                for p in chain_polylines(pieces, None, s) {
                    paths.push(ExtrusionEntity::Path(ExtrusionPath::new(
                        Polyline3::from_polyline(&p, 0),
                        ExtrusionRole::Brim,
                        flow.mm3_per_mm()?,
                        w,
                        height,
                    )));
                }
            }
            if single {
                break;
            }
        }
        Ok(paths)
    };
    let mut prologue = vec![];
    let lead = s.unscaled(f.u(if shear > 0. { bb.min } else { bb.max }));
    let limit = shear * lead + f.offset + f.shift;
    let h = o.layers[0].height;
    let mut z = o.layers[0].print_z - h;
    while h > EPSILON && z > limit - h {
        let paths = band_paths(z, h, width)?;
        if !paths.is_empty() {
            prologue.push(orca_slicer::print::Layer { height: h, print_z: z, belt_brim: paths, ..Default::default() });
        }
        z -= h;
    }
    prologue.reverse();
    let mut layers = Vec::with_capacity(o.layers.len());
    for (l, w) in o.layers.iter().zip(widths) {
        if w > 0. {
            width = w;
        }
        layers.push(band_paths(l.print_z, l.height, width)?);
    }
    print.objects[index].belt_prologue = prologue;
    for (l, paths) in print.objects[index].layers.iter_mut().zip(layers) {
        l.belt_brim = paths;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Scale = Scale::Standard;
    const MM: Coord = 1_000_000;

    fn frame(shear: f64, x: bool) -> Frame {
        Frame { x, shear, shift: 0., offset: 0., scale: S }
    }
    fn square(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> ExPolygon {
        ExPolygon { contour: BoundingBox::new(Point::new(x0, y0), Point::new(x1, y1)).polygon(), holes: vec![] }
    }
    fn holed(size: Coord, hole: [Coord; 4]) -> ExPolygon {
        let mut out = square(0, 0, size, size);
        let mut ring = square(hole[0], hole[1], hole[2], hole[3]).contour;
        ring.points.reverse();
        out.holes.push(ring);
        out
    }
    fn area(e: &[ExPolygon]) -> f64 {
        e.iter().map(ExPolygon::area).sum::<f64>() * 1e-12
    }
    fn near(a: f64, b: f64, relative: f64) -> bool {
        (a - b).abs() <= relative * b.abs()
    }
    fn brim(outer: bool, inner: bool, width: Coord, gap: Coord, leading: Coord) -> Brim {
        Brim { outer, inner, width, gap, leading, lateral: 0 }
    }
    fn covers(region: &[ExPolygon], x: Coord, y: Coord) -> bool {
        region.iter().any(|e| e.contains(Point::new(x, y), true))
    }

    // The scenarios of the pinned tests/libslic3r/test_belt_brim.cpp.

    #[test]
    fn sweeping_a_box() {
        let src = [square(0, 0, 10 * MM, 10 * MM)];
        let out = sweep(&src, Point::new(0, -5 * MM));
        assert_eq!(out.len(), 1);
        assert!(out[0].holes.is_empty());
        let bb = out.extents();
        assert_eq!((bb.min, bb.max), (Point::new(0, -5 * MM), Point::new(10 * MM, 10 * MM)));
        assert!(near(area(&out), 150., 1e-6));
        let out = sweep(&src, Point::new(0, 0));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].area(), src[0].area());
        let out = sweep(&src, Point::new(3 * MM, 3 * MM));
        assert!(near(area(&out), 100. + 18f64.sqrt() * (10. * 2f64.sqrt()), 1e-6));
    }

    #[test]
    fn sweeping_closes_holes_narrower_than_the_sweep() {
        let down = Point::new(0, -5 * MM);
        let out = sweep(&[holed(20 * MM, [5 * MM, 9 * MM, 15 * MM, 11 * MM])], down);
        assert_eq!(out.len(), 1);
        assert!(out[0].holes.is_empty());
        let out = sweep(&[holed(20 * MM, [5 * MM, 4 * MM, 15 * MM, 16 * MM])], down);
        assert_eq!((out.len(), out[0].holes.len()), (1, 1));
        let hole = BoundingBox::from_points(&out[0].holes[0].points, false);
        assert_eq!(hole.size().y, 7 * MM);
        // edges parallel to the sweep make degenerate parallelograms
        let out = sweep(&[square(0, 0, 10 * MM, 10 * MM)], Point::new(4 * MM, 0));
        assert_eq!(out.len(), 1);
        assert_eq!((out.extents().min.x, out.extents().max.x), (0, 14 * MM));
        let mut reversed = square(0, 0, 10 * MM, 10 * MM);
        reversed.contour.points.reverse();
        let out = sweep(&[reversed], down);
        assert!(!out.is_empty());
        assert_eq!(out.extents().min.y, -5 * MM);
    }

    #[test]
    fn flattening_rescales_only_the_shear_axis() {
        for shear in [0.1, 0.5, 1.0, 3.0] {
            for x in [true, false] {
                let f = frame(shear, x);
                let stretch = (1. + shear * shear).sqrt();
                assert!(near(f.stretch(), stretch, 1e-12));
                let mut l = holed(20 * MM, [2 * MM, 2 * MM, 4 * MM, 4 * MM]);
                l.contour.points = [(0, 0), (20, 0), (20, 6), (6, 6), (6, 20), (0, 20)]
                    .map(|(x, y)| Point::new(x * MM, y * MM))
                    .into();
                let mut round = vec![l.clone()];
                f.rescale(&mut round, f.stretch());
                f.rescale(&mut round, 1. / f.stretch());
                assert_eq!(round[0].holes.len(), 1);
                for (a, b) in l.contours().zip(round[0].contours()) {
                    assert_eq!(a.points.len(), b.points.len());
                    for (&a, &b) in a.points.iter().zip(&b.points) {
                        assert!((a.x - b.x).abs() <= 2 && (a.y - b.y).abs() <= 2);
                        assert_eq!(f.v(a), f.v(b));
                    }
                }
                let mut unit = vec![square(0, 0, MM, MM)];
                f.rescale(&mut unit, f.stretch());
                let size = unit.extents().size();
                assert!(near(S.unscaled(f.u(size)), stretch, 1e-5), "{shear} {x}");
            }
        }
    }

    #[test]
    fn lines_walk_an_exact_lattice() {
        let (pitch, anchor) = (420, 1000);
        let lines = |lo: Coord, hi: Coord, anchor: Coord| -> Vec<Coord> {
            (lattice(lo, pitch, anchor)..hi).step_by(pitch as usize).collect()
        };
        assert!(lines(anchor + 100, anchor + 300, anchor).is_empty());
        assert_eq!(lines(anchor - 10, anchor + 10, anchor), [anchor]);
        let wide = lines(anchor, anchor + 5 * pitch, anchor);
        assert_eq!(wide.len(), 5);
        assert!(wide.windows(2).all(|w| w[1] - w[0] == pitch));
        // a lattice point on a shared bound belongs to the upper band only
        let bound = anchor + 2 * pitch;
        let (lower, upper) = (lines(anchor, bound, anchor), lines(bound, bound + 2 * pitch, anchor));
        assert!(!lower.contains(&bound) && upper.contains(&bound));
        assert_eq!((lower.len(), upper.len()), (2, 2));
        assert_eq!(lines(-3 * pitch, -pitch, 0), [-3 * pitch, -2 * pitch]);
        assert!(lines(1000, 1000, 0).is_empty() && lines(1000, 500, 0).is_empty());
    }

    #[test]
    fn a_region_without_an_apron_is_the_plate_brim() {
        let f = frame(1., false);
        let footprint = vec![square(0, 0, 20 * MM, 20 * MM)];
        let (width, gap) = (3 * MM, MM);
        let region = f.region(footprint.clone(), &brim(true, false, width, gap, 0));
        // the belt region is offset on the flattened belt
        let mut flat = footprint.clone();
        f.rescale(&mut flat, f.stretch());
        let join = Join::new(JoinType::Round, S.scale(0.0125));
        let inner = offset_ex(&vec![flat[0].contour.clone()], gap as f32, join);
        let mut expected = diff_ex(&offset_ex(&inner, width as f32, join), &inner);
        f.rescale(&mut expected, 1. / f.stretch());
        assert!(near(area(&region), area(&expected), 1e-6), "{} {}", area(&region), area(&expected));
        assert!(f.region(footprint.clone(), &brim(false, false, width, gap, 5 * MM)).is_empty());
        let apron = f.region(footprint, &brim(true, false, 0, 0, 5 * MM));
        assert!(!apron.is_empty());
        assert!(apron.extents().min.y < 0 && apron.extents().max.y <= 2);
    }

    #[test]
    fn the_inner_ring_stays_inside_its_hole() {
        let f = frame(1., false);
        let washer = holed(40 * MM, [10 * MM, 10 * MM, 30 * MM, 30 * MM]);
        let region = f.region(vec![washer.clone()], &brim(false, true, 3 * MM, MM, 0));
        assert!(area(&region) > 0.);
        let bb = region.extents();
        assert!(bb.min.x >= 10 * MM && bb.min.y >= 10 * MM && bb.max.x <= 30 * MM && bb.max.y <= 30 * MM);
        assert!(f.region(vec![washer], &brim(false, false, 3 * MM, MM, 0)).is_empty());
    }

    #[test]
    fn leading_edge_only_keeps_the_downhill_half() {
        let region = [square(0, 0, 20 * MM, 20 * MM)];
        for shear in [1., -1.] {
            let kept = frame(shear, false).leading_edge(&region, 8.);
            let bb = kept.extents();
            if shear > 0. {
                assert!(bb.max.y <= 8 * MM + 2 && bb.min.y < 8 * MM);
            } else {
                assert!(bb.min.y >= 8 * MM - 2 && bb.max.y > 8 * MM);
            }
            let share = if shear > 0. { 8. / 20. } else { 12. / 20. };
            assert!(near(area(&kept), area(&region) * share, 0.01));
            assert_eq!((bb.min.x, bb.max.x), (0, 20 * MM));
        }
        let f = frame(1., false);
        assert!(near(area(&f.leading_edge(&region, 30.)), area(&region), 0.001));
        assert!(f.leading_edge(&region, -5.).is_empty());
        assert!(f.leading_edge(&[], 8.).is_empty());
    }

    #[test]
    fn the_apron_follows_the_sign_of_the_shear() {
        let footprint = vec![square(0, 0, 20 * MM, 20 * MM)];
        let apron = brim(true, false, 0, 0, 5 * MM);
        let down = frame(1., false).region(footprint.clone(), &apron);
        let up = frame(-1., false).region(footprint, &apron);
        assert!(!down.is_empty() && !up.is_empty());
        assert!(down.extents().min.y < 0);
        assert!(up.extents().max.y > 20 * MM);
    }

    #[test]
    fn an_outer_brim_leaves_the_space_between_contact_islands_empty() {
        let f = frame(1., false);
        let footprint = vec![square(0, 0, 10 * MM, 10 * MM), square(14 * MM, 0, 24 * MM, 10 * MM)];
        let region = f.region(footprint.clone(), &brim(true, false, 3 * MM, 0, 0));
        assert!(!region.is_empty());
        for x in [12 * MM, 10 * MM + MM / 2, 13 * MM + MM / 2] {
            assert!(!covers(&region, x, 5 * MM), "{x}");
        }
        assert!(covers(&region, -MM, 5 * MM));
        let region = f.region(footprint, &brim(true, false, 3 * MM, 0, 5 * MM));
        assert!(region.extents().min.y <= -5 * MM);
    }
}
