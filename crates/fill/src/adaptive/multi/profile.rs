use super::*;
fn clip(f: &mut Vec<V>, c: V, side: f64, (w0, w1): (f64, f64), (a, b): (f64, f64), cut: bool, drop: bool) {
    let r0 = a.max(f[0].0);
    let r1 = b.min(f.last().unwrap().0);
    if r1 <= r0 {
        return;
    }
    let ia = f.partition_point(|p| p.0 <= r0);
    let ib = f.partition_point(|p| p.0 < r1);
    let interp = |a: V, b: V, x: f64| if b.0 > a.0 { a.1 + (x - a.0) / (b.0 - a.0) * (b.1 - a.1) } else { b.1 };
    let mut local = vec![V(r0, interp(f[ia - 1], f[ia], r0))];
    local.extend_from_slice(&f[ia..ib]);
    local.push(V(r1, interp(f[ib - 1], f[ib], r1)));
    let beyond = |p: V| side * (c.0 * p.0 + c.1 - p.1) - 1.;
    let mut ranges: Vec<(f64, f64)> = vec![];
    for pair in local.windows(2) {
        let (p, q) = (pair[0], pair[1]);
        if q.0 <= p.0 {
            continue;
        }
        let (u, v) = (beyond(p), beyond(q));
        if u <= 0. && v <= 0. {
            continue;
        }
        let x = p.0 + u / (u - v) * (q.0 - p.0);
        let (lo, hi) = (if u > 0. { p.0 } else { x }, if v > 0. { q.0 } else { x });
        if let Some(prev) = ranges.last_mut()
            && prev.1 >= lo
        {
            prev.1 = hi
        } else {
            ranges.push((lo, hi))
        }
    }
    ranges.retain_mut(|(l, h)| {
        if *h < w0 || *l > w1 || drop && ((*l <= r0 && r0 == a) || (*h >= r1 && r1 == b)) {
            return false;
        }
        if cut {
            *l = l.max(w0);
            *h = h.min(w1)
        }
        true
    });
    if ranges.is_empty() {
        return;
    }
    let y = |x| {
        let i = local.partition_point(|p| p.0 < x).clamp(1, local.len() - 1);
        interp(local[i - 1], local[i], x)
    };
    let mut out = f[..ia].to_vec();
    let mut push = |p: V| {
        if out.last().is_none_or(|q| p.0 > q.0 || (p.1 - q.1).abs() > 2.) {
            out.push(p)
        }
    };
    let mut ranges = ranges.into_iter().peekable();
    for point in local.iter().copied().map(Some).chain([None]) {
        while let Some((l, h)) = ranges.next_if(|r| point.is_none_or(|p| r.1 < p.0)) {
            push(V(l, y(l)));
            push(V(l, c.0 * l + c.1));
            push(V(h, c.0 * h + c.1));
            push(V(h, y(h)))
        }
        if let Some(p) = point
            && ranges.peek().is_none_or(|&(l, h)| p.0 < l || p.0 > h)
        {
            push(p)
        }
    }
    for &p in &f[ib..] {
        push(p)
    }
    *f = out
}
impl Path {
    pub(super) fn profile(&self, lines: &[Stroke], reach: f64) -> Vec<V> {
        let mut f = self.pts.clone();
        let n = self.turn.len();
        let sharp = |b: usize| lines[self.lines[b]].family != 0 && lines[self.lines[b + 1]].family != 0;
        let x = |b: usize| self.pts[b + 1].0;
        let window = |b: usize| {
            let l = (0..b).rev().find(|&i| self.turn[i] != self.turn[b]).map_or(self.pts[0].0, x);
            let r = (b + 1..n).find(|&i| self.turn[i] != self.turn[b]).map_or(self.pts.last().unwrap().0, x);
            (l, r)
        };
        for pass in [false, true] {
            for b in 0..n {
                if sharp(b) != pass {
                    continue;
                }
                for &c in &self.cuts[b] {
                    clip(
                        &mut f,
                        c,
                        self.turn[b],
                        if pass { (x(b), x(b)) } else { window(b) },
                        (x(b) - reach, x(b) + reach),
                        !pass,
                        pass,
                    )
                }
            }
        }
        for &(c, b) in &self.pushes {
            clip(&mut f, c, self.turn[b], window(b), (x(b) - reach, x(b) + reach), true, true)
        }
        let mut pts: Vec<V> = vec![];
        for p in f {
            while let [.., a, b] = pts.as_slice()
                && (*b - *a).cross(p - *b).abs() <= 1e-9 * (*b - *a).norm() * (p - *b).norm()
            {
                pts.pop();
            }
            pts.push(p)
        }
        pts
    }
}
