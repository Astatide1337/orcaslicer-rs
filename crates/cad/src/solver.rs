//! SketchConstraints.cpp: central differences, damped normal equations.
use super::*;
use SketchConstraintType::*;
fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn residual(x: &[f64], initial: &[f64], constraints: &[SketchConstraintDef]) -> Result<Vec<f64>> {
    let mut out = Vec::new();
    let p = |i: i32| -> Result<[f64; 2]> {
        let n = usize::try_from(i).map_err(|_| "Missing point")? * 2;
        Ok(x.get(n..n + 2).ok_or("Invalid point")?.try_into().unwrap())
    };
    for k in constraints {
        let [a, b] = p(k.a)?;
        match k.kind {
            Fix => {
                let i = k.a as usize * 2;
                out.extend([a - initial[i], b - initial[i + 1]])
            }
            LockX => out.push(a - k.value),
            LockY => out.push(b - k.value),
            _ => {
                let [c, d] = p(k.b)?;
                let (u, v) = (c - a, d - b);
                match k.kind {
                    Coincident => out.extend([-u, -v]),
                    DistanceX => out.push(u - k.value),
                    DistanceY => out.push(v - k.value),
                    SymmetricAboutX => out.extend([u, b + d]),
                    SymmetricAboutY => out.extend([v, a + c]),
                    Horizontal => out.push(-v),
                    Vertical => out.push(-u),
                    Distance => out.push(u.hypot(v) - k.value),
                    _ => {
                        let [e, f] = p(k.c)?;
                        match k.kind {
                            Midpoint => out.extend([a - 0.5 * (c + e), b - 0.5 * (d + f)]),
                            PointOnLine => {
                                let l = (e - c).hypot(f - d);
                                out.push(
                                    if l > 1e-12 { ((a - c) * (f - d) - (b - d) * (e - c)).abs() / l } else { 0. }
                                        - k.value,
                                )
                            }
                            _ => {
                                let [g, h] = p(k.d)?;
                                let (w, z) = (g - e, h - f);
                                let cross = u * z - v * w;
                                let product = u * w + v * z;
                                match k.kind {
                                    EqualLength => out.push(u.hypot(v) - w.hypot(z)),
                                    Parallel => out.push(cross),
                                    Perpendicular => out.push(product),
                                    Symmetric => {
                                        out.extend([product, (0.5 * (a + c) - e) * z - (0.5 * (b + d) - f) * w])
                                    }
                                    Angle => out.push(cross.atan2(product) - k.value),
                                    _ => return Err("Unsupported constraint"),
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}
// Symmetric positive definite system after damping. Pivot the largest
// original diagonal first as in Eigen's LDLT.
fn step(mut a: Vec<Vec<f64>>, mut b: Vec<f64>, lambda: f64) -> Vec<f64> {
    let n = b.len();
    let mut order: Vec<_> = (0..n).collect();
    for (i, row) in a.iter_mut().enumerate() {
        row[i] += lambda * (1. + row[i]);
    }
    for i in 0..n {
        let mut k = i;
        for j in i + 1..n {
            if a[j][j] > a[k][k] {
                k = j;
            }
        }
        a.swap(i, k);
        for row in &mut a {
            row.swap(i, k)
        }
        b.swap(i, k);
        order.swap(i, k);
        let t: Vec<_> = (0..i).map(|j| a[i][j] * a[j][j]).collect();
        a[i][i] -= dot(&t, &a[i]);
        for j in i + 1..n {
            a[j][i] = (a[j][i] - dot(&t, &a[j])) / a[i][i];
        }
    }
    for i in 0..n {
        b[i] -= dot(&a[i], &b[..i]);
    }
    for i in (0..n).rev() {
        b[i] /= a[i][i];
        for j in i + 1..n {
            b[i] -= a[j][i] * b[j];
        }
    }
    let mut dx = vec![0.; n];
    for (i, v) in order.into_iter().zip(b) {
        dx[i] = v;
    }
    dx
}
pub fn solve(points: &mut [[f64; 2]], cs: &[SketchConstraintDef]) -> Result<()> {
    if cs.is_empty() {
        return Ok(());
    }
    if points.len() > 256 || cs.len() > 1024 {
        // Already satisfied constraints need no dense matrix, including
        // large scripted profiles split across many independent loops.
        let r = residual(points.as_flattened(), points.as_flattened(), cs)?;
        if r.iter().all(|&value| value == 0.) {
            return Ok(());
        }
        return Err("Sketch exceeds dense solver limits");
    }
    let initial = points.as_flattened();
    let mut x = initial.to_vec();
    let eval = |p: &[f64]| residual(p, initial, cs);
    let mut r = eval(&x)?;
    let mut lambda = 1e-3;
    for _ in 0..200 {
        let norm = dot(&r, &r).sqrt();
        if norm < 1e-10 {
            break;
        }
        let mut j = Vec::new();
        for i in 0..x.len() {
            let old = x[i];
            x[i] = old + 1e-7;
            let plus = eval(&x)?;
            x[i] = old - 1e-7;
            let minus = eval(&x)?;
            x[i] = old;
            j.push(plus.iter().zip(minus).map(|(a, b)| (a - b) / 2e-7).collect::<Vec<_>>());
        }
        let a: Vec<Vec<_>> = j.iter().map(|u| j.iter().map(|v| dot(u, v)).collect()).collect();
        let g: Vec<_> = j.iter().map(|v| -dot(v, &r)).collect();
        let mut accepted = false;
        for _ in 0..12 {
            let dx = step(a.clone(), g.clone(), lambda);
            let trial: Vec<_> = x.iter().zip(dx).map(|(v, d)| v + d).collect();
            let rc = eval(&trial)?;
            if dot(&rc, &rc).sqrt() < norm {
                x = trial;
                r = rc;
                lambda = (lambda * 0.4).max(1e-12);
                accepted = true;
                break;
            }
            lambda *= 3.;
        }
        if !accepted {
            break;
        }
    }
    if !x.iter().all(|v| v.is_finite()) || !dot(&r, &r).is_finite() || dot(&r, &r).sqrt() >= 1e-8 {
        return Err("Sketch constraints did not converge");
    }
    points.as_flattened_mut().copy_from_slice(&x);
    Ok(())
}
impl Feature {
    pub fn solve_sketch(&mut self) -> Result<()> {
        if self.kind != CadFeatureType::Sketch {
            return Err("Expected a sketch");
        }
        if self.entities.is_empty() {
            return solve(&mut self.profile.points, &self.constraints);
        }
        if self.entity_constraints.is_empty() {
            return Ok(());
        }
        use EntityType::*;
        use SketchPointRole::*;
        let mut ids = Vec::new();
        let mut points = Vec::new();
        for e in &self.entities {
            let mut row = [-1; 3];
            let mut add = |role: SketchPointRole, p| {
                row[role as usize] = points.len() as i32;
                points.push(p);
            };
            if matches!(e.kind, Line | Arc | Point) {
                add(P0, e.p0)
            }
            if matches!(e.kind, Line | Arc) {
                add(P1, e.p1)
            }
            if matches!(e.kind, Circle | Arc) {
                add(Center, e.center)
            }
            ids.push(row);
        }
        let id = |i: i32, r: SketchPointRole| {
            ids.get(i as usize).map(|row| row[r as usize]).filter(|&p| p >= 0).ok_or("Invalid entity point")
        };
        let round = |i: i32| self.entities.get(i as usize).filter(|e| matches!(e.kind, Arc | Circle)).map(|e| e.radius);
        let mut cs = Vec::new();
        for k in &self.entity_constraints {
            let (a, b) = (k.ea, k.eb);
            let mut t = SketchConstraintDef { kind: k.kind, value: k.value, ..Default::default() };
            match k.kind {
                EqualRadius if round(a).is_some() && round(a) == round(b) => continue,
                Radius | Diameter => {
                    if round(a).is_none() || k.value <= 0. || !k.value.is_finite() {
                        return Err("Invalid radial dimension");
                    }
                    continue;
                }
                Concentric => {
                    t.kind = Coincident;
                    t.a = id(a, Center)?;
                    t.b = id(b, Center)?
                }
                PointOnObject => {
                    t.a = id(a, k.ra)?;
                    if let Some(r) = round(b) {
                        t.kind = Distance;
                        t.b = id(b, Center)?;
                        t.value = r;
                    } else {
                        t.kind = PointOnLine;
                        t.b = id(b, P0)?;
                        t.c = id(b, P1)?;
                        t.value = 0.;
                    }
                }
                Collinear => {
                    t.kind = Parallel;
                    t.a = id(a, P0)?;
                    t.b = id(a, P1)?;
                    t.c = id(b, P0)?;
                    t.d = id(b, P1)?;
                    cs.push(SketchConstraintDef { kind: PointOnLine, a: t.c, b: t.a, c: t.b, ..Default::default() });
                }
                Parallel | Perpendicular | Angle | EqualLength => {
                    t.a = id(a, P0)?;
                    t.b = id(a, P1)?;
                    t.c = id(b, P0)?;
                    t.d = id(b, P1)?
                }
                Midpoint | PointOnLine => {
                    t.a = id(a, k.ra)?;
                    t.b = id(b, P0)?;
                    t.c = id(b, P1)?
                }
                Symmetric => {
                    t.a = id(a, k.ra)?;
                    t.b = id(b, k.rb)?;
                    t.c = id(k.ec, P0)?;
                    t.d = id(k.ec, P1)?
                }
                Tangent => match (round(a), round(b)) {
                    (Some(x), Some(y)) => {
                        t.kind = Distance;
                        t.a = id(a, Center)?;
                        t.b = id(b, Center)?;
                        t.value = x + y
                    }
                    (Some(r), None) | (None, Some(r)) => {
                        let (circle, line) = if round(a).is_some() { (a, b) } else { (b, a) };
                        t.kind = PointOnLine;
                        t.a = id(circle, Center)?;
                        t.b = id(line, P0)?;
                        t.c = id(line, P1)?;
                        t.value = r
                    }
                    _ => return Err("Expected circle or arc for tangent"),
                },
                Fix | LockX | LockY => t.a = id(a, k.ra)?,
                Coincident | Distance | Horizontal | Vertical | DistanceX | DistanceY | SymmetricAboutX
                | SymmetricAboutY => {
                    t.a = id(a, k.ra)?;
                    t.b = id(b, k.rb)?
                }
                _ => return Err("Unsupported entity constraint"),
            }
            cs.push(t)
        }
        solve(&mut points, &cs)?;
        for (e, row) in self.entities.iter_mut().zip(ids) {
            for (p, i) in [&mut e.p0, &mut e.p1, &mut e.center].into_iter().zip(row) {
                if i >= 0 {
                    *p = points[i as usize]
                }
            }
            if e.kind == Circle {
                e.p0 = e.center;
            }
            if e.kind == Arc {
                let [x, y] = e.center;
                let angle = |[u, v]: [f64; 2]| (v - y).atan2(u - x);
                let length = |[u, v]: [f64; 2]| (u - x).hypot(v - y);
                let start = angle(e.p0);
                let mut sweep = angle(e.p1) - start;
                if e.end_angle >= e.start_angle && sweep < 0. {
                    sweep += std::f64::consts::TAU
                }
                if e.end_angle < e.start_angle && sweep > 0. {
                    sweep -= std::f64::consts::TAU
                }
                e.start_angle = start;
                e.end_angle = start + sweep;
                e.radius = (length(e.p0) + length(e.p1)) * 0.5;
            }
        }
        for k in &self.entity_constraints {
            if !matches!(k.kind, Radius | Diameter) {
                continue;
            }
            let e = &mut self.entities[k.ea as usize];
            e.radius = if k.kind == Diameter { k.value * 0.5 } else { k.value };
            if e.kind == Arc {
                let [x, y] = e.center;
                for p in [&mut e.p0, &mut e.p1] {
                    let (u, v) = (p[0] - x, p[1] - y);
                    let n = u.hypot(v);
                    if n > 1e-12 {
                        *p = [x + e.radius / n * u, y + e.radius / n * v]
                    }
                }
            }
        }
        Ok(())
    }
}

fn root(parents: &mut [usize], mut i: usize) -> usize {
    while parents[i] != i {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
}

impl Feature {
    pub fn endpoint_dof(&self) -> Option<i32> {
        if self.entity_constraints.is_empty() {
            return Some(-1);
        }
        endpoint_counts(&self.entities, self.entity_constraints.iter()).map(|(free, _)| free)
    }
}

// SolveSpace System::SolveBySubstitution tags the left parameter even
// when both sides already resolve to the same parameter. Count each tag
// once, preserving the order of substitutions in redundant sketches.
// Also count the remaining parameters per independent solve component.
pub(super) fn endpoint_counts<'a>(
    entities: &[SketchEntity],
    constraints: impl Iterator<Item = &'a SketchEntityConstraintDef>,
) -> Option<(i32, i32)> {
    use EntityType::*;
    use SketchPointRole::*;
    let mut counts = Vec::with_capacity(entities.len());
    for e in entities {
        counts.push(match e.kind {
            Line => 4,
            Point | Ellipse => 2,
            Circle => {
                if e.radius > 1e-9 {
                    3
                } else {
                    2
                }
            }
            Arc | EllipseArc => 6,
            BSpline => 2 * e.ctrl.len() as i32,
        });
    }
    let mut groups = (0..entities.len()).collect::<Vec<_>>();
    let mut parents = (0..entities.len() * 4).collect::<Vec<_>>();
    let mut tagged = vec![false; parents.len()];
    let point = |i: i32, role| {
        let i = usize::try_from(i).ok()?;
        let e = entities.get(i)?;
        let p = match (e.kind, role) {
            (Line | Arc | Point, P0) => e.p0,
            (Line | Arc, P1) => e.p1,
            _ => return None,
        };
        Some((i * 4 + usize::from(role == P1) * 2, p))
    };
    let mut relations = 0;
    for c in constraints {
        if matches!(c.kind, Parallel | Perpendicular | EqualRadius | Tangent) {
            let (a, b) = (usize::try_from(c.ea).ok()?, usize::try_from(c.eb).ok()?);
            let (e, f) = (entities.get(a)?, entities.get(b)?);
            let d = |e: &SketchEntity| glam::DVec2::from(e.p1) - glam::DVec2::from(e.p0);
            match c.kind {
                Parallel if d(e).perp_dot(d(f)) == 0. => {}
                Perpendicular if d(e).dot(d(f)) == 0. => {}
                EqualRadius if e.radius == f.radius => {}
                Tangent => {
                    let (l, curve) = if e.kind == Line { (e, f) } else { (f, e) };
                    let r = glam::DVec2::from(curve.center) - glam::DVec2::from(l.p0);
                    if d(l).perp_dot(r).abs() / d(l).length() != curve.radius {
                        return None;
                    }
                }
                _ => return None,
            }
            let (u, v) = (root(&mut groups, a), root(&mut groups, b));
            groups[u] = v;
            relations += 1;
            continue;
        }
        let (a, p) = point(c.ea, c.ra)?;
        let (b, q) = point(c.eb, c.rb)?;
        let axes = match c.kind {
            Coincident => 0..2,
            Horizontal => 1..2,
            Vertical => 0..1,
            _ => return None,
        };
        for k in axes {
            if p[k] != q[k] {
                return None;
            }
            let (u, v) = (root(&mut parents, a + k), root(&mut parents, b + k));
            parents[u] = v;
            if !std::mem::replace(&mut tagged[u], true) {
                counts[u / 4] -= 1;
            }
        }
        let u = root(&mut groups, a / 4);
        let v = root(&mut groups, b / 4);
        groups[u] = v;
    }
    let mut sizes = vec![0; entities.len()];
    for (i, count) in counts.into_iter().enumerate() {
        sizes[root(&mut groups, i)] += count;
    }
    let equations = relations + entities.iter().filter(|e| e.kind == Arc).count() as i32;
    Some((sizes.iter().sum::<i32>() - equations, sizes.into_iter().max().unwrap_or(0)))
}
