//! Central edge classification, bead counts and transition ribs.
use super::{Graph, fraction, norm};
use crate::Strategy;
use orca_geometry::{Line, Point};
use std::cmp::Ordering;

#[derive(Clone, Copy)]
struct Mid {
    pos: i64,
    lower: i64,
    radius: i64,
}
#[derive(Clone, Copy)]
struct Span {
    start: i64,
    end: i64,
    half: i64,
    rest: f64,
    target: f64,
    lower: i64,
}
struct Transitions<'a> {
    g: &'a mut Graph,
    s: &'a Strategy,
    filter: i64,
    deviation: i64,
    mids: Vec<Vec<Mid>>,
    ends: Vec<Vec<(i64, i64)>>,
}
impl Graph {
    pub(super) fn length(&self, i: usize) -> i64 {
        let e = self.edges[i];
        norm(self.nodes[e.to].p - self.nodes[e.from].p)
    }
    pub(super) fn outgoing(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let e = self.edges[i];
        std::iter::successors(e.next, |&j| self.edges[self.edges[j].twin].next).take_while(move |&j| j != e.twin)
    }
    pub(super) fn around(&self, v: usize) -> impl Iterator<Item = usize> + '_ {
        let i = self.nodes[v].incident;
        std::iter::once(i).chain(self.outgoing(self.edges[i].twin))
    }
    pub(super) fn distance_up(&self, i: usize) -> Option<i64> {
        let e = self.edges[i];
        match self.nodes[e.to].radius.cmp(&self.nodes[e.from].radius) {
            Ordering::Greater => Some(0),
            Ordering::Less => None,
            Ordering::Equal => self.outgoing(i).filter_map(|j| self.distance_up(j)).min().map(|d| d + self.length(i)),
        }
    }
    pub(super) fn upward(&self, i: usize) -> bool {
        let e = self.edges[i];
        match self.nodes[e.to].radius.cmp(&self.nodes[e.from].radius) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => match (self.distance_up(i), self.distance_up(e.twin)) {
                (Some(a), Some(b)) => a < b,
                (Some(_), _) => true,
                (_, Some(_)) => false,
                _ => self.nodes[e.to].p < self.nodes[e.from].p,
            },
        }
    }
    pub(super) fn maximum(&self, v: usize, strict: bool) -> bool {
        let r = self.nodes[v].radius;
        r != 0
            && self.around(v).all(|i| {
                let e = self.edges[i];
                self.edges[e.twin].next.is_some()
                    && if strict { self.nodes[e.to].radius <= r } else { self.distance_up(i).is_none() }
            })
    }
    pub(super) fn end_central(&self, i: usize) -> bool {
        self.edges[i].central && !self.outgoing(i).any(|j| self.edges[j].central)
    }
    fn filter_gap(&mut self, i: usize, count: i64, dist: i64, s: &Strategy) -> bool {
        let r = self.nodes[self.edges[i].to].radius;
        let small = s.scale.scaled(0.01);
        let candidate = self.outgoing(i).find(|&j| {
            let e = self.edges[j];
            let d = self.nodes[e.to].p - self.nodes[e.from].p;
            self.nodes[e.to].radius >= r || d.x * d.x + d.y * d.y <= small * small
        });
        let Some(j) = candidate else { return false };
        let e = self.edges[j];
        let c = self.nodes[e.to].count;
        let distance = dist + self.length(j);
        let dissolve = if c == count {
            true
        } else if c < 0 {
            self.filter_gap(j, count, distance, s)
        } else {
            distance < s.scale.scaled(0.4) && (c - count).abs() == 1
        };
        if dissolve {
            self.edges[j].central = true;
            self.edges[e.twin].central = true;
            let v = &mut self.nodes[e.to];
            v.count = s.optimal_count(v.radius * 2);
            v.ratio = 0.;
        }
        dissolve
    }
    pub fn transition(&mut self, s: &Strategy, filter_outer: bool, filter: i64, deviation: i64) {
        let cap = (s.angle as f64 * 0.5).sin() as f32;
        let threshold = s.transition_thickness(0) / 2;
        for i in 0..self.edges.len() {
            let e = self.edges[i];
            let (a, b) = (self.nodes[e.from], self.nodes[e.to]);
            self.edges[i].central = !e.rib
                && a.radius.max(b.radius) >= threshold
                && ((a.radius - b.radius).abs() as f32) < self.length(i) as f32 * cap;
        }
        // filterCentral tests isLocalMaximum() && !isLocalMaximum(), so it never fires.
        if filter_outer {
            for i in 0..self.edges.len() {
                let e = self.edges[i];
                if e.prev.is_none() {
                    self.edges[i].central = false;
                    self.edges[e.twin].central = false
                }
            }
        }
        for e in &self.edges {
            if e.central {
                self.nodes[e.to].count = s.optimal_count(self.nodes[e.to].radius * 2)
            }
        }
        for v in 0..self.nodes.len() {
            if self.maximum(v, false) {
                if self.nodes[v].radius < 0 {
                    self.nodes[v].radius =
                        self.around(v).map(|i| self.nodes[self.edges[i].to].radius + self.length(i)).min().unwrap()
                }
                self.nodes[v].count = s.optimal_count(self.nodes[v].radius * 2);
            }
        }
        for i in 0..self.edges.len() {
            if self.end_central(i) {
                self.filter_gap(i, self.nodes[self.edges[i].to].count, 0, s);
            }
        }
        let n = self.edges.len();
        let mut tr =
            Transitions { g: self, s, filter, deviation, mids: vec![Vec::new(); n], ends: vec![Vec::new(); n] };
        tr.generate_mids();
        tr.filter_mids();
        tr.generate_ends();
        tr.apply();
        // LimitedBeadingStrategy inherits the empty nonlinear thickness list.
    }
    fn split_side(&mut self, i: usize, mid: usize) -> usize {
        let e = self.edges[i];
        let mut first = i;
        let mut last = i;
        while let Some(j) = self.edges[first].prev {
            first = j
        }
        while let Some(j) = self.edges[last].next {
            last = j
        }
        let source = Line::new(self.nodes[self.edges[first].from].p, self.nodes[self.edges[last].to].p);
        let p = self.nodes[mid].p;
        let q = source.closest(p, false).1;
        self.nodes[mid].radius = norm(p - q);
        let base = self.add_node(q);
        self.nodes[base].radius = 0;
        self.edges[i].to = mid;
        let second = self.add_edge(mid, e.to, None, false);
        let out = self.add_edge(mid, base, Some(i), true);
        let back = self.add_edge(base, mid, None, true);
        self.pair(out, back);
        self.edges[out].transition = true;
        self.edges[back].transition = true;
        self.edges[back].next = Some(second);
        self.edges[second].prev = Some(back);
        self.edges[second].next = e.next;
        if let Some(j) = e.next {
            self.edges[j].prev = Some(second);
            self.nodes[e.to].incident = j
        }
        self.nodes[e.from].incident = i;
        self.nodes[mid].incident = out;
        self.nodes[base].incident = back;
        self.edges[i].central = true;
        self.edges[second].central = true;
        second
    }
    fn insert(&mut self, i: usize, p: Point, count: i64) -> usize {
        let mid = self.add_node(p);
        let twin = self.edges[i].twin;
        let left = self.split_side(i, mid);
        let right = self.split_side(twin, mid);
        self.pair(i, right);
        self.pair(left, twin);
        self.nodes[mid].count = count;
        left
    }
}
impl Transitions<'_> {
    fn central(&self, i: usize) -> Vec<usize> {
        self.g.outgoing(i).filter(|&j| self.g.edges[j].central).collect()
    }
    fn generate_mids(&mut self) {
        for (i, e) in self.g.edges.iter().enumerate() {
            let (a, b) = (self.g.nodes[e.from], self.g.nodes[e.to]);
            if !e.central || a.radius >= b.radius {
                continue;
            }
            for lower in a.count..b.count {
                let radius = (self.s.transition_thickness(lower) / 2).clamp(a.radius, b.radius);
                let pos = self.g.length(i) * (radius - a.radius) / (b.radius - a.radius);
                self.mids[i].push(Mid { pos, lower, radius })
            }
        }
    }
    fn nearby(&self, i: usize, m: Mid, dist: i64, up: bool) -> Vec<usize> {
        let mut found = Vec::new();
        if dist > self.filter {
            return found;
        }
        for j in self.central(i) {
            let e = self.g.edges[j];
            let len = self.g.length(j);
            let aligned = self.g.upward(j);
            let k = if aligned { j } else { e.twin };
            let dev = (m.radius - self.g.nodes[e.from].radius).abs();
            if dev * if (m.lower % 2 != 0) == up { 2 } else { 1 } > self.deviation {
                return Vec::new();
            }
            if self.mids[k]
                .iter()
                .any(|t| t.lower == m.lower && dist + if aligned { t.pos } else { len - t.pos } < self.filter)
            {
                found.push(k)
            } else {
                let other = self.nearby(j, m, dist + len, up);
                if other.is_empty() {
                    return Vec::new();
                }
                found.extend(other);
            }
        }
        found
    }
    fn replace(&mut self, i: usize, from: i64, to: i64) {
        let v = self.g.edges[i].to;
        if self.g.nodes[v].count != from {
            return;
        }
        self.g.nodes[v].count = to;
        for j in self.central(i) {
            self.replace(j, from, to)
        }
    }
    fn trim(&mut self, i: usize, d: i64, max: i64, count: i64) -> bool {
        if d > max {
            return false;
        }
        let children = self.central(i);
        let mut remove = children.is_empty() && d < max;
        for j in children {
            remove |= self.trim(j, d + self.g.length(j), max, count)
        }
        if remove {
            self.g.nodes[self.g.edges[i].to].count = count
        }
        remove
    }
    fn halves(&self, n: i64) -> (i64, i64) {
        let a = self.s.anchor(n);
        let len = self.s.transitioning_length(n);
        ((a * len as f32) as i64, ((1. - a as f64) * len as f64) as i64)
    }
    fn filter_mids(&mut self) {
        for i in 0..self.mids.len() {
            for up in [true, false] {
                let Some(&m) = (if up { self.mids[i].last() } else { self.mids[i].first() }) else { break };
                let (lo, hi) = self.halves(m.lower);
                let (j, d, half, count) = if up {
                    (i, self.g.length(i) - m.pos, hi, m.lower)
                } else {
                    (self.g.edges[i].twin, m.pos, lo, m.lower + 1)
                };
                let nearby = self.nearby(j, m, d, up);
                for &k in &nearby {
                    self.replace(j, m.lower + i64::from(up), count);
                    self.mids[k].retain(|t| t.lower != m.lower);
                }
                if self.trim(j, d, half, count) || !nearby.is_empty() {
                    if up {
                        self.mids[i].pop();
                    } else {
                        self.mids[i].remove(0);
                    }
                }
            }
        }
    }
    fn going_down(&self, i: usize, d: i64, max: i64, n: i64) -> bool {
        let e = self.g.edges[i];
        let v = self.g.nodes[e.to];
        if v.radius == 0 {
            return true;
        }
        if v.count > n + 1 {
            return false;
        }
        let up = v.radius >= self.g.nodes[e.from].radius;
        let len = self.g.length(i);
        if let Some(m) = if up { self.mids[i].first() } else { self.mids[e.twin].last() }
            && m.lower == n
            && d + if up { m.pos } else { len - m.pos } < max
        {
            return true;
        }
        if d + len > max {
            return false;
        }
        if v.count < n || v.count == n && v.ratio <= 0. {
            return true;
        }
        let next = self.central(i);
        !next.is_empty() && next.into_iter().all(|j| self.going_down(j, d + len, max, n))
    }
    fn span(&mut self, i: usize, t: Span) -> bool {
        let len = self.g.length(i);
        let e = self.g.edges[i];
        if t.end <= len {
            let (k, pos) = if self.g.upward(i) { (i, t.end) } else { (e.twin, len - t.end) };
            let pair = (pos, t.lower + i64::from(t.target != 0.));
            if self.ends[k].first().is_some_and(|x| pos < x.0) {
                self.ends[k].insert(0, pair)
            } else {
                self.ends[k].push(pair)
            }
            return false;
        }
        let end = t.end - len;
        let rest = (t.target - (t.rest - t.target) * end as f64 / (t.start - t.end) as f64) as f32;
        let up = t.target > t.rest;
        let mut down = true;
        let children = self.central(i);
        let branch = children.len() > 1;
        for j in children {
            if branch && up && self.going_down(j, 0, end + t.half, t.lower) {
                continue;
            }
            down &= self.span(j, Span { start: 0, end, rest: rest as f64, ..t })
        }
        if !up || !down {
            self.g.nodes[e.to].ratio = rest;
            self.g.nodes[e.to].count = t.lower
        }
        down
    }
    fn generate_ends(&mut self) {
        for i in 0..self.mids.len() {
            for k in 0..self.mids[i].len() {
                let m = self.mids[i][k];
                let (lo, hi) = self.halves(m.lower);
                for (j, start, half, target) in
                    [(self.g.edges[i].twin, self.g.length(i) - m.pos, lo, 0.), (i, m.pos, hi, 1.)]
                {
                    self.span(
                        j,
                        Span {
                            start,
                            end: start + half,
                            half,
                            rest: self.s.anchor(m.lower) as f64,
                            target,
                            lower: m.lower,
                        },
                    );
                }
            }
        }
    }
    fn apply(&mut self) {
        for i in 0..self.ends.len() {
            let twin = self.g.edges[i].twin;
            if self.ends[twin].is_empty() {
                continue;
            }
            let len = self.g.length(i);
            for (pos, n) in std::mem::take(&mut self.ends[twin]) {
                self.ends[i].push((len - pos, n))
            }
        }
        let snap = self.s.scale.scaled(0.02);
        for (i, ends) in self.ends.iter_mut().enumerate() {
            if ends.is_empty() {
                continue;
            }
            ends.sort_by_key(|x| x.0);
            let e = self.g.edges[i];
            let len = self.g.length(i);
            let a = self.g.nodes[e.from].p;
            let ab = self.g.nodes[e.to].p - a;
            let mut j = i;
            for &(pos, n) in ends.iter() {
                let close = if pos < len / 2 { e.from } else { e.to };
                if (pos < snap || pos > len - snap) && self.g.nodes[close].count == n {
                    self.g.nodes[close].ratio = 0.;
                    continue;
                }
                let p = a + if len < 1 { Point::new(pos, 0) } else { fraction(ab, pos, len) };
                j = self.g.insert(j, p, n);
            }
        }
    }
}
