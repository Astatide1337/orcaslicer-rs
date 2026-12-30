use super::*;
use orca_geometry::MultiPoint;
use orca_geometry::{Safety, diff_clipped, intersection_clipped, intersection_with};

#[derive(Default)]
struct Slice {
    base: Paths,
    bottom: Paths,
    count: usize,
}
impl Slice {
    fn append(&mut self, base: Paths, bottom: Paths) {
        if !base.is_empty() || !bottom.is_empty() {
            self.count += 1;
            self.base.extend(base);
            self.bottom.extend(bottom)
        }
    }
    fn finish(self) -> (Paths, Paths) {
        if self.count > 1 { (union(&self.base), union(&self.bottom)) } else { (self.base, self.bottom) }
    }
}
fn remove_small(ps: &mut Paths) {
    ps.retain(|p| p.area().abs() >= TINY_AREA)
}
fn contact(
    v: &TreeModelVolumes<'_>,
    root: &route::Node,
    first: &mut usize,
    layers: &mut Vec<Paths>,
    bed: &Polygon,
    floors: &[Polygon],
) -> Paths {
    let s = v.settings;
    let initial = *first;
    let scale = Scale::Standard;
    let front = layers[0].clone();
    if !root.gracious && initial > 0 {
        let mut rest = front.clone();
        let stop = PI * (0.2 * (root.radius as f64).powi(2)).max(0.5 * (s.branch as f64).powi(2));
        let mut extra = vec![];
        let count = if floors.is_empty() { initial } else { (5 * root.radius / s.layer_height) as usize };
        for i in (0..initial).rev().take(count) {
            let j = if i + 1 == initial { initial } else { i };
            rest = diff_clipped(&rest, &v.collision(0, false)[j], Safety::Offset, scale);
            let mut cut = false;
            if let Some(floor) = floors.get(i) {
                let before = rest.iter().map(Polygon::area).sum::<f64>();
                rest = diff(&rest, std::slice::from_ref(floor));
                cut = rest.iter().map(Polygon::area).sum::<f64>() < before - TINY_AREA;
            }
            remove_small(&mut rest);
            if rest.iter().map(Polygon::area).sum::<f64>() < stop {
                break;
            }
            extra.push(rest.clone());
            if cut {
                break;
            }
        }
        *first -= extra.len();
        layers.splice(..0, extra.into_iter().rev());
    }
    if s.bottom_layers == 0 || initial == 0 || (!root.gracious && !floors.is_empty()) {
        return vec![];
    }
    let mut contacts = if s.on_model && s.bottom > 0 {
        if *first == initial {
            front.clone()
        } else {
            intersection_clipped(&layers[0], std::slice::from_ref(bed), Safety::Offset, scale)
        }
    } else {
        intersection_clipped(&layers[0], &v.placeable(0)[initial], Safety::Offset, scale)
    };
    remove_small(&mut contacts);
    if contacts.is_empty() && s.on_model { front } else { contacts }
}
pub(super) fn draw(
    v: &mut TreeModelVolumes<'_>,
    p: &SlicingParameters,
    bed: &Polygon,
    nodes: &[route::Node],
    placer: &mut InterfacePlacer,
    counts: &InterfaceCounts,
    support_count: usize,
) {
    let s = v.settings;
    let scale = Scale::Standard;
    let floors = std::mem::take(&mut v.floors);
    let mut slices: Vec<Slice> = vec![];
    let v = &*v;
    let floors = &floors;
    let grow = |root: &route::Node| {
        let mut roofs = vec![];
        let mut tree = BTreeMap::<usize, Slice>::new();
        let mut stack: Vec<_> = root.parents.iter().rev().map(|&id| (root, id)).collect();
        while let Some((n, id)) = stack.pop() {
            let is_root = n.child.is_none();
            let mut path = vec![(n.point, n.radius)];
            let mut end = &nodes[id];
            loop {
                path.push((end.point, end.radius));
                if end.parents.len() != 1 {
                    break;
                }
                end = &nodes[end.parents[0]]
            }
            stack.extend(end.parents.iter().rev().map(|&id| (end, id)));
            let (mut first, mut parts) = branch::slices(s, p, &path, n.layer, is_root, end.parents.is_empty());
            let collision = v.collision(0, true);
            parts.truncate(collision.len().saturating_sub(first));
            for (j, ps) in parts.iter_mut().enumerate() {
                let clipped = diff_clipped(ps, &collision[first + j], Safety::Offset, scale);
                *ps = intersection_with(&clipped, std::slice::from_ref(bed), Safety::Offset);
                if let Some(floor) = floors.get(first + j) {
                    *ps = diff(ps, std::slice::from_ref(floor))
                }
                remove_small(ps)
            }
            let empty = parts.iter().take_while(|ps| ps.is_empty()).count();
            if empty == parts.len() {
                continue;
            }
            parts.drain(..empty);
            first += empty;
            let mut contacts = if is_root && (n.gracious || empty == 0 || floors.is_empty()) {
                contact(v, n, &mut first, &mut parts, bed, floors)
            } else {
                vec![]
            };
            if counts.top > 0 {
                let mut current = Some(end);
                while let Some(el) = current {
                    if el.pending == 0 {
                        break;
                    }
                    if el.recovery <= counts.top
                        && el.layer >= first
                        && let Some(ps) = parts.get_mut(el.layer - first)
                        && !ps.is_empty()
                    {
                        roofs.push((el.layer, el.recovery, std::mem::take(ps)))
                    }
                    if el.layer == n.layer {
                        break;
                    }
                    current = el.child.map(|i| &nodes[i])
                }
            }
            for (i, ps) in parts.into_iter().enumerate() {
                tree.entry(first + i).or_default().append(ps, std::mem::take(&mut contacts))
            }
        }
        (roofs, tree.into_iter().map(|(i, slice)| (i, slice.finish())).collect::<Vec<_>>())
    };
    let roots: Vec<_> = nodes.iter().filter(|n| n.child.is_none() && !n.parents.is_empty()).collect();
    for (roofs, tree) in roots.into_par_iter().map(grow).collect::<Vec<_>>() {
        for (layer, depth, paths) in roofs {
            placer.add_roof(p, s, counts, layer, depth, paths)
        }
        for (i, (base, bottom)) in tree {
            if slices.len() <= i {
                slices.resize_with(i + 1, Slice::default)
            }
            slices[i].append(base, bottom)
        }
    }
    if s.raft.is_empty() {
        let tips: Paths = nodes
            .iter()
            .filter(|n| n.layer == 0 && n.parents.is_empty() && !n.model && n.roof && n.radius > 0)
            .map(|n| {
                let mut tip = Polygon::circle_segments(n.radius as f64, 25);
                tip.translate(n.point);
                tip
            })
            .collect();
        if !tips.is_empty() {
            let tips = diff_clipped(&union(&tips), &v.collision(0, true)[0], Safety::None, scale);
            let tips = intersection(&tips, std::slice::from_ref(bed));
            if slices.is_empty() {
                slices.push(Slice::default())
            }
            slices[0].append(tips, vec![]);
        }
    }
    slices.truncate(support_count);
    let finish = |(j, slice): (usize, Slice)| {
        let (ps, mut bottom) = slice.finish();
        let smoothed = crate::smooth::smooth_outward(union(&ps), s.line_width);
        let mut ps = polygons_simplify(&smoothed, s.resolution.min(30000.));
        if !ps.is_empty()
            && let Some(t) = placer.contacts.get(&j)
        {
            ps = diff(&ps, &t.polygons);
            bottom = diff(&bottom, &t.polygons);
        }
        if !bottom.is_empty() {
            ps = diff(&ps, &bottom);
        }
        if !ps.is_empty() {
            ps = union(&ps);
        }
        (ps, bottom)
    };
    let slices: Vec<_> = slices.into_par_iter().enumerate().map(finish).collect();
    for (j, (ps, bottom)) in slices.into_iter().enumerate() {
        if !bottom.is_empty() {
            let mut layer = s.layer(p, j, Kind::BottomContact);
            layer.polygons = bottom;
            placer.bottom.push(layer)
        }
        if !ps.is_empty() {
            let mut base = s.layer(p, j, Kind::Base);
            base.polygons = ps;
            placer.base.push(base)
        }
    }
}
