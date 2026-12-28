/* Copyright (c) 2007-2014 Massachusetts Institute of Technology
 *
 * Permission is hereby granted, free of charge, to any person obtaining
 * a copy of this software and associated documentation files (the
 * "Software"), to deal in the Software without restriction, including
 * without limitation the rights to use, copy, modify, merge, publish,
 * distribute, sublicense, and/or sell copies of the Software, and to
 * permit persons to whom the Software is furnished to do so, subject to
 * the following conditions:
 *
 * The above copyright notice and this permission notice shall be
 * included in all copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
 * EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
 * MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
 * NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE
 * LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
 * OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION
 * WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
 */
// NLopt sbplx.c and nldrmd.c, specialized for the single bounded
// contour distance [0,1] in libnest2d's NfpPlacer.
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-13 * (a.abs() + b.abs())
}

pub(super) fn minimize(start: f64, limit: usize, score: impl Fn(f64) -> f64) -> (f64, f64) {
    let mut best = (start, score(start));
    let mut step = 0.25;
    for d in [1. - start, start] {
        if d > 0. && d < step {
            step = d * 0.75;
        }
    }
    let mut calls = 1;
    while calls < limit {
        let (x, _) = best;
        let mut y = x + step;
        if y > 1. {
            y = if 1. - x > step.abs() * 0.1 { 1. } else { x - step.abs() };
        }
        if y < 0. {
            y = if x > step.abs() * 0.1 { 0. } else { x + step.abs() };
        }
        if close(x, y) {
            break;
        }
        let diameter = (x - y).abs();
        let mut simplex = [best, (y, score(y))];
        calls += 1;
        if simplex[1].1 <= best.1 {
            best = simplex[1];
        }
        let spread = loop {
            let h = usize::from(simplex[1].1 >= simplex[0].1);
            let (c, fl) = simplex[1 - h];
            let (old, fh) = simplex[h];
            if (c - old).abs() < 0.25 * diameter || calls >= limit {
                break fh - fl;
            }
            macro_rules! trial {
                ($factor:expr) => {{
                    let v = (c + $factor * (c - old)).clamp(0., 1.);
                    if close(v, c) || close(v, old) {
                        break fh - fl;
                    }
                    let f = score(v);
                    calls += 1;
                    if f <= best.1 {
                        best = (v, f);
                    }
                    if calls >= limit {
                        return best;
                    }
                    (v, f)
                }};
            }
            let r = trial!(1.);
            simplex[h] = if r.1 < fl {
                let e = trial!(2.);
                if e.1 >= r.1 { r } else { e }
            } else {
                let k = trial!(if fh <= r.1 { -0.5 } else { 0.5 });
                if k.1 < r.1 && k.1 < fh { k } else { trial!(-0.5) }
            };
        };
        let high = best.1 + spread;
        if high == best.1 || (high - best.1).abs() < 1e-20 * 0.5 * (high.abs() + best.1.abs()) {
            break;
        }
        step = if best.0 == x { -step * 0.25 } else { (step * 0.25).copysign(best.0 - x) };
    }
    best
}

// The circle fit is a single two-variable subspace, with a hard 30-call budget.
pub(super) fn circle(points: &[orca_geometry::Point]) -> (orca_geometry::Point, f64) {
    use orca_geometry::{BoundingBox, Point};
    let b = BoundingBox::from_points(points, true);
    let center = super::pack::NestCenter::nest_center(b);
    let extent = b.min.distance_to(b.max);
    let project = |[x, y]: [f64; 2]| Point::rounded(center.x as f64 + extent * x, center.y as f64 + extent * y);
    let score = |v| {
        let c = project(v);
        points.iter().map(|q| q.distance_to(c)).fold(0., f64::max)
    };
    let mut best = ([0.; 2], score([0.; 2]));
    let mut calls = 1;
    let mut step = [0.5f64; 2];

    let mut delta = [0f64; 2];
    'outer: while calls < 30 {
        let mut perm = [0, 1];
        if delta[perm[1]].abs() > delta[perm[0]].abs() {
            perm.swap(0, 1);
        }
        let initial = best;
        macro_rules! evaluate {
            ($v:expr) => {{
                let v = $v;
                let s = score(v);
                calls += 1;
                if s <= best.1 {
                    best = (v, s);
                }
                if calls >= 30 {
                    break 'outer;
                }
                (v, s)
            }};
        }
        let mut simplex = [initial; 3];
        for (i, &k) in perm.iter().enumerate() {
            // CHECK_EVAL updates x even while the simplex is being built.
            let mut v = best.0;
            v[k] += step[k];
            if v[k] > 1. {
                v[k] = if 1. - initial.0[k] > 0.1 * step[k].abs() { 1. } else { initial.0[k] - step[k].abs() };
            }
            if v[k] < -1. {
                v[k] = if initial.0[k] + 1. > 0.1 * step[k].abs() { -1. } else { initial.0[k] + step[k].abs() };
            }
            if close(v[k], initial.0[k]) {
                break 'outer;
            }
            simplex[i + 1] = evaluate!(v);
        }
        let mut diameter = 0.;
        let spread = loop {
            let mut ids = [0, 1, 2];
            ids.sort_by(|&i, &j| simplex[i].1.total_cmp(&simplex[j].1));
            let [l, m, h] = ids;
            let (xl, fl) = simplex[l];
            let (xh, fh) = simplex[h];
            let diam = (xl[0] - xh[0]).abs() + (xl[1] - xh[1]).abs();
            if diameter == 0. {
                diameter = diam;
            }
            if diam < diameter * 0.25 {
                break fh - fl;
            }
            let c = std::array::from_fn::<_, 2, _>(|k| (xl[k] + simplex[m].0[k]) * 0.5);
            macro_rules! trial {
                ($center:expr,$old:expr,$factor:expr) => {{
                    let v = std::array::from_fn::<_, 2, _>(|k| {
                        ($center[k] + $factor * ($center[k] - $old[k])).clamp(-1., 1.)
                    });
                    if [$center, $old].iter().any(|q| close(q[0], v[0]) && close(q[1], v[1])) {
                        break fh - fl;
                    }
                    evaluate!(v)
                }};
            }
            let r = trial!(c, xh, 1.);
            if r.1 < fl {
                let e = trial!(c, xh, 2.);
                simplex[h] = if e.1 >= r.1 { r } else { e };
            } else if r.1 < simplex[m].1 {
                simplex[h] = r;
            } else {
                let k = trial!(c, xh, if fh <= r.1 { -0.5 } else { 0.5 });
                if k.1 < r.1 && k.1 < fh {
                    simplex[h] = k;
                } else {
                    let mut collapsed = false;
                    for (i, pt) in simplex.iter_mut().enumerate() {
                        if i != l {
                            let v = std::array::from_fn(|k| xl[k] - 0.5 * (xl[k] - pt.0[k]));
                            if [xl, pt.0].iter().any(|q| close(q[0], v[0]) && close(q[1], v[1])) {
                                collapsed = true;
                                break;
                            }
                            *pt = evaluate!(v);
                        }
                    }
                    if collapsed {
                        break fh - fl;
                    }
                }
            }
        };
        let high = best.1 + spread;
        if high == best.1 || (high - best.1).abs() < 0.001 * 0.5 * (high.abs() + best.1.abs()) {
            break;
        }
        for i in 0..2 {
            delta[i] = best.0[i] - initial.0[i];
            step[i] = if delta[i] == 0. { -step[i] * 0.25 } else { (step[i] * 0.25).copysign(delta[i]) };
        }
    }
    (project(best.0), best.1)
}
