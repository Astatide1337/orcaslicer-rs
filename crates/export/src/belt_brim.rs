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
    fn region(
        &self,
        mut footprint: Vec<ExPolygon>,
        o: &orca_slicer::print::PrintObject,
        pitch: Coord,
    ) -> Vec<ExPolygon> {
        let c = &o.config;
        let s = self.scale;
        let spacing = s.unscaled(pitch);
        let width = s.scaled((c.brim_width / spacing / 2.).floor() * spacing * 2.);
        let gap = s.scaled(c.brim_object_gap);
        let leading = s.scaled(c.leading_brim_length);
        let lateral = s.scaled(c.extra_brim_width);
        let join = Join::new(JoinType::Round, s.scale(0.0125));
        self.rescale(&mut footprint, self.stretch());
        let mut out = vec![];
        if c.brim_type != InnerOnly {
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
        if matches!(c.brim_type, InnerOnly | OuterAndInner) {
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
    let mut region = f.region(footprint, o, spacing);
    if region.is_empty() {
        return Ok(());
    }
    if c.brim_type == LeadingEdgeOnly {
        let mut bb = region.extents();
        bb.offset(s.scale(1.));
        region = f.strip(&region, first, s.unscaled(f.u(if shear > 0. { bb.min } else { bb.max })));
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
        let mut u = if single {
            s.scaled(f.cutoff(z - wall))
        } else {
            let start = s.scaled(a.min(b));
            start + (anchor - start).rem_euclid(pitch)
        };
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

    #[test]
    fn reversed_belt_clips_the_contact_strip_across_x() {
        let scale = Scale::Standard;
        let f = Frame { x: true, shear: -1., shift: 10., offset: 0.25, scale };
        let p = BoundingBox::new(Point::new(0, 0), Point::new_scale(scale, 4., 3.)).polygon();
        let footprint = union_ex(&[p][..]);
        let strip = f.strip(&footprint, f.cutoff(8.25), f.cutoff(8.5));
        assert_eq!(strip.extents().min, Point::new_scale(scale, 1.75, 0.));
        assert_eq!(strip.extents().max, Point::new_scale(scale, 2., 3.));
    }
}
