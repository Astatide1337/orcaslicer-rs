//! Headless wipe tower placement, PartPlate.cpp.
use super::*;
use orca_config::{DynamicConfig as Config, Value};
use orca_geometry::{BoundingBox, Join, Point, Polygon, Safety, Scale, diff_clipped, offset_polygon};
use orca_wipetower::{Footprint, footprint, nearest_clear_anchor, outline, resolve_type};

#[derive(Default, Debug)]
pub struct WipeTowerRelocation {
    pub moved: bool,
    pub overlaps_objects: bool,
}
#[derive(Debug)]
pub struct TowerPolygon {
    pub position: [f64; 3],
    pub size: [f64; 3],
    pub brim: f32,
    pub polygon: Polygon,
    pub relocation: WipeTowerRelocation,
}
impl PartPlate {
    pub fn estimate_wipe_tower_footprint(
        &self,
        m: &Model,
        c: &Config,
        count: usize,
        global: bool,
    ) -> Result<Footprint> {
        let mut ids = self.extruders(m, c, true, true, false)?;
        for id in 1.. {
            if ids.len() >= count {
                break;
            }
            if !ids.contains(&id) {
                ids.push(id)
            }
        }
        let extra = c.int("wipe_tower_filament").unwrap_or_default();
        if c.bool("enable_prime_tower") == Some(true) && ids.len() > 1 && extra > 0 && !ids.contains(&extra) {
            ids.push(extra)
        }
        if ids.is_empty() {
            return Ok(Footprint::default());
        }
        let default = c.float("layer_height").unwrap_or(0.08);
        let mut layer = f64::MAX;
        let mut height = 0f64;
        for (j, o) in m.objects.iter().enumerate() {
            if !global && !self.instances().any(|k| k.0 == j && self.contain_instance_totally(k)) {
                continue;
            }
            layer = layer.min(o.config.float("layer_height").unwrap_or(default));
            for (i, inst) in o.instances.iter().enumerate() {
                if global || self.contain_instance_totally((j, i)) {
                    height = height.max(
                        o.instance_convex_hull_bounding_box(inst, true)
                            .map_err(|_| "convex hull merge required")?
                            .size()[2],
                    )
                }
            }
        }
        if layer == f64::MAX {
            layer = default
        }
        let slots = ids.into_iter().filter(|&id| id > 0).map(|id| (id - 1) as u32).collect::<Vec<_>>();
        Ok(footprint(c, resolve_type(c), &slots, layer, height))
    }
    pub fn wipe_tower_obstacles(&self, m: &Model, c: &Config) -> Result<Vec<Polygon>> {
        let mut obstacles = vec![];
        for k in self.instances() {
            let (o, i) = lookup(m, k)?;
            if !i.printable {
                continue;
            }
            let mut hull = o.convex_hull_2d(i.transform, self.scale).map_err(|_| "convex hull merge required")?;
            if hull.points.len() < 3 {
                continue;
            }
            let shift = Point::new_scale(self.scale, self.origin[0], self.origin[1]);
            for p in &mut hull.points {
                *p -= shift
            }
            let brim = if o.config.int("brim_type").or_else(|| c.int("brim_type")).is_some_and(|t| t != 6) {
                o.config.float("brim_width").or_else(|| c.float("brim_width")).unwrap_or_default()
            } else {
                0.
            };
            obstacles.extend(offset_polygon(&hull, self.scale.scaled(brim + 1.) as f32, Join::default()));
        }
        Ok(obstacles)
    }
    pub fn estimate_wipe_tower_polygon(
        &self,
        m: &Model,
        c: &Config,
        count: usize,
        global: bool,
        relocate: bool,
    ) -> Result<TowerPolygon> {
        let f = self.estimate_wipe_tower_footprint(m, c, count, global)?;
        let obstacles = if relocate { Some(self.wipe_tower_obstacles(m, c)?) } else { None };
        self.place_wipe_tower(c, f, obstacles.as_deref())
    }
    pub fn place_wipe_tower(&self, c: &Config, f: Footprint, obstacles: Option<&[Polygon]>) -> Result<TowerPolygon> {
        let coord = |key| {
            c.floats(key)
                .and_then(|v| v.get(self.index).or(v.first()))
                .copied()
                .map(|x| x as f32)
                .ok_or_else(|| format!("missing {key}"))
        };
        let (w, d) = (f.width as f32, f.depth as f32);
        let scale = self.scale;
        let poly = outline(c, resolve_type(c), Footprint { width: w as f64, depth: d as f64, ..f }, scale);
        let b = BoundingBox::from_points(&poly.points, false);
        let u = |x| scale.unscaled(x);
        let brim = f.brim_width as f32
            + 0f64.max(u(b.max.x) - w as f64).max(u(b.max.y) - d as f64).max(-u(b.min.x)).max(-u(b.min.y)) as f32;
        let axis = |j: usize, dim: f32, saved: f32| {
            let min = (self.volume.bbox.min[j] - self.origin[j]) as f32;
            let end = min + self.size[j] as f32 - dim;
            let lo = min + (1. + brim);
            let hi = lo.max(end - (1. + brim));
            let (a, b) = (min + (15. + brim), end - (15. + brim));
            let (a, b) = if a > b { (lo, hi) } else { (a, b) };
            let moved = saved < lo - 5. || saved > hi + 5.;
            (if moved { saved.clamp(a, b) } else { saved.clamp(lo, hi) }, moved, a, b, lo, hi)
        };
        let (sx, sy) = (coord("wipe_tower_x")?, coord("wipe_tower_y")?);
        let (mut x, mx, ax, bx, lx, hx) = axis(0, w, sx);
        let (mut y, my, ay, by, ly, hy) = axis(1, d, sy);
        let mut relocation = WipeTowerRelocation::default();
        let point = |x, y| Point::new(scale.scaled_f32(x), scale.scaled_f32(y));
        let rect =
            |x: f32, y: f32| BoundingBox::new(point(x - brim, y - brim), point(x + w + brim, y + d + brim)).polygon();
        if let Some(obs) = obstacles
            && (mx || my)
        {
            relocation.moved = true;
            let mut tower = rect(0., 0.);
            let angle = c.float("wipe_tower_rotation_angle").unwrap_or_default().to_radians();
            if angle != 0. {
                for p in &mut tower.points {
                    *p = p.rotated(angle)
                }
            }
            let placed = point(x, y);
            if nearest_clear_anchor(BoundingBox::new(placed, placed), &tower, obs, placed, scale).is_none() {
                let clear = |a, b| nearest_clear_anchor(BoundingBox::new(a, b), &tower, obs, point(sx, sy), scale);
                if let Some(p) = clear(point(ax, ay), point(bx, by)).or_else(|| clear(point(lx, ly), point(hx, hy))) {
                    x = u(p.x) as f32;
                    y = u(p.y) as f32
                } else {
                    relocation.overlaps_objects = true
                }
            }
        }
        Ok(TowerPolygon {
            position: [x as f64, y as f64, 0.],
            size: [f.width, f.depth, f.height],
            polygon: rect(x, y),
            brim,
            relocation,
        })
    }
}
impl PartPlate {
    /// How far a tower that is being dragged has to move back, from its corners on the bed.
    pub fn hold_tower(&self, min: [f64; 2], max: [f64; 2]) -> [f64; 2] {
        let s = self.scale;
        let mut bed = self.get_shared_printable_polygon();
        if bed.points.is_empty() {
            bed = self.volume.polygon.clone();
        }
        let tower = BoundingBox::new(Point::new_scale(s, min[0], min[1]), Point::new_scale(s, max[0], max[1]));
        move_inside(tower, bed, s.scaled(1.), s).map(f64::from)
    }
}
impl PartPlateList {
    pub fn set_default_wipe_tower_pos_for_plate(
        &self,
        m: &Model,
        c: &mut Config,
        index: usize,
        init: bool,
        n9: bool,
    ) -> Result<()> {
        let p = self.plates.get(index).ok_or("invalid plate")?;
        let mut f = p.estimate_wipe_tower_footprint(m, c, if init { 2 } else { 0 }, false)?;
        if !init && (f.width.abs() < EPSILON || f.depth.abs() < EPSILON) {
            f = p.estimate_wipe_tower_footprint(m, c, 2, false)?
        }
        let margin = 15f32 + f.brim_width as f32;
        let mut x = if c.int("printer_structure") == Some(2) { 0f32 } else { 165. };
        let mut y = if n9 { 160f32 } else { 250. };
        let mut b = p.volume.bbox;
        for e in &p.volume.extruders {
            if b.min[0] < e.bbox.min[0] {
                b.min = e.bbox.min
            }
            if b.max[0] > e.bbox.max[0] {
                b.max = e.bbox.max
            }
        }
        let [xmin, xmax, ymax] = if p.volume.polygon.points.is_empty() {
            [0.; 3]
        } else {
            [b.min[0] - p.origin[0], b.max[0] - p.origin[0], b.max[1] - p.origin[1]]
        };
        if (x + margin) as f64 + f.width > xmax {
            x = (xmax - f.width - margin as f64) as f32
        } else if (x as f64) < xmin + margin as f64 {
            x = (xmin + margin as f64) as f32
        }
        if (y + margin) as f64 + f.depth > ymax {
            y = (ymax - f.depth - margin as f64) as f32
        } else {
            y = y.max(margin)
        }
        let s = p.scale;
        let mut bed = p.get_shared_printable_polygon();
        if bed.points.is_empty() {
            bed = p.volume.polygon.clone()
        }
        let origin = Point::new_scale(s, p.origin[0], p.origin[1]);
        for q in &mut bed.points {
            *q -= origin
        }
        let tower = BoundingBox::new(
            Point::new_scale(s, x as f64, y as f64),
            Point::new_scale(s, x as f64 + f.width, y as f64 + f.depth),
        );
        let shift = if bed.points.is_empty() { [0.; 2] } else { move_inside(tower, bed, s.scaled_f32(margin), s) };
        for (key, pos) in [("wipe_tower_x", x + shift[0]), ("wipe_tower_y", y + shift[1])] {
            let mut v = c.floats(key).unwrap_or_default().to_vec();
            let first = *v.first().ok_or_else(|| format!("missing {key}"))?;
            v.resize(self.plates.len(), first);
            v[index] = pos as f64;
            c.set(key, Value::Floats(v)).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

// GCode/WipeTower.cpp: move_box_inside_polygon.
fn move_inside(mut tower: BoundingBox, bed: Polygon, margin: i64, s: Scale) -> [f32; 2] {
    let b = BoundingBox::from_points(&bed.points, false);
    let size = b.size();
    if tower.size().x >= size.x - 2 * margin || tower.size().y >= size.y - 2 * margin {
        return [0.; 2];
    }
    let offset = |min: i64, max: i64| 0i64.clamp(min + margin, max - margin);
    let mut shift = Point::new(
        offset(b.min.x - tower.min.x, b.max.x - tower.max.x),
        offset(b.min.y - tower.min.y, b.max.y - tower.max.y),
    );
    if bed.area().abs() < size.x as f64 * size.y as f64 * (1. - EPSILON) {
        tower.offset(margin.max(0) as f64 - s.scaled_epsilon());
        tower.translate(shift);
        let fits = |delta| {
            let mut t = tower;
            t.translate(delta);
            diff_clipped(&[t.polygon()], std::slice::from_ref(&bed), Safety::None, s).is_empty()
        };
        let mut lo = Point::default();
        let mut hi = b.center() - tower.center();
        if !fits(lo) && fits(hi) {
            for _ in 0..12 {
                let mid = Point::new((lo.x + hi.x) / 2, (lo.y + hi.y) / 2);
                if fits(mid) { hi = mid } else { lo = mid }
            }
            shift += hi;
        }
    }
    [s.unscaled_f32(shift.x), s.unscaled_f32(shift.y)]
}

#[cfg(test)]
mod upstream {
    //! OrcaSlicer v2.5.5, tests/fff_print/test_wipe_tower.cpp, "The wipe tower
    //! placement clamp follows a non-rectangular bed outline".
    use super::*;

    const S: Scale = Scale::Standard;

    fn square_at(x: f64, y: f64, side: f64) -> BoundingBox {
        BoundingBox::new(Point::new_scale(S, x, y), Point::new_scale(S, x + side, y + side))
    }

    fn lands_inside(mut tower: BoundingBox, bed: &Polygon, shift: [f32; 2], pad: i64) -> bool {
        tower.translate(Point::new_scale(S, shift[0].into(), shift[1].into()));
        tower.offset(pad as f64);
        diff_clipped(&[tower.polygon()], std::slice::from_ref(bed), Safety::None, S).is_empty()
    }

    fn near(shift: [f32; 2], expected: [f32; 2]) {
        assert!(
            (shift[0] - expected[0]).abs() <= 1e-6 && (shift[1] - expected[1]).abs() <= 1e-6,
            "{shift:?} is not {expected:?}"
        );
    }

    #[test]
    fn placement_clamp_follows_a_non_rectangular_bed_outline() {
        let margin = S.scale(1.) as i64;
        // make_circle_num_segments(100 mm, 6).
        let hexagon = Polygon::new(
            (0..6)
                .map(|i| {
                    let a = f64::from(i) * std::f64::consts::PI / 3.;
                    Point::rounded(S.scale(100.) * a.cos(), S.scale(100.) * a.sin())
                })
                .collect(),
        );
        let square = Polygon::new(
            [[0., 0.], [200., 0.], [200., 200.], [0., 200.]].map(|[x, y]| Point::new_scale(S, x, y)).to_vec(),
        );
        let clamp = |tower, bed: &Polygon, margin| move_inside(tower, bed.clone(), margin, S);

        near(clamp(square_at(50., 50., 30.), &square, margin), [0., 0.]);
        near(clamp(square_at(185., 50., 30.), &square, margin), [-16., 0.]);
        near(clamp(square_at(-15., -15., 30.), &hexagon, margin), [0., 0.]);

        let corner = square_at(55., 50., 30.);
        assert!(!lands_inside(corner, &hexagon, [0., 0.], margin));
        assert!(lands_inside(corner, &hexagon, clamp(corner, &hexagon, margin), margin));
        // An unresolved automatic brim width arrives as a negative margin.
        let brim = S.scale(-0.5) as i64;
        assert!(lands_inside(corner, &hexagon, clamp(corner, &hexagon, brim), 0));

        near(clamp(square_at(-200., -200., 400.), &hexagon, margin), [0., 0.]);
    }
}
