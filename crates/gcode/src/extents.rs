//! GCode/PrintExtents.cpp and RetractWhenCrossingPerimeters.cpp.
use orca_geometry::{
    Aabb, AabbTreeIndirect, BoundingBox, ExPolygon, Point, Polyline, Scale, Surface, clip_all_to_bbox, diff_pl,
};
use orca_toolpath::ExtrusionEntity;

pub struct InternalRegions<'a> {
    islands: Vec<&'a ExPolygon>,
    tree: AabbTreeIndirect<2>,
}
impl<'a> InternalRegions<'a> {
    pub fn new(surfaces: impl IntoIterator<Item = &'a Surface>) -> Self {
        let islands: Vec<_> =
            surfaces.into_iter().filter(|s| s.surface_type.is_internal()).map(|s| &s.expolygon).collect();
        let bounds: Vec<_> = islands
            .iter()
            .map(|p| {
                let b = BoundingBox::from_points(&p.contour.points, true);
                let min = [b.min.x as f64, b.min.y as f64];
                let max = [b.max.x as f64, b.max.y as f64];
                (Aabb { min, max }, std::array::from_fn(|i| (min[i] + max[i]) * 0.5))
            })
            .collect();
        Self { islands, tree: AabbTreeIndirect::new(&bounds) }
    }
    pub fn travel_inside_internal_regions(&self, travel: &Polyline, scale: Scale) -> bool {
        let b = BoundingBox::from_points(&travel.points, true);
        let mut expanded = b;
        expanded.offset(scale.scaled_epsilon());
        let mut inside = false;
        self.tree.visit(
            |r| {
                r.max[0] >= b.min.x as f64
                    && r.max[1] >= b.min.y as f64
                    && r.min[0] <= b.max.x as f64
                    && r.min[1] <= b.max.y as f64
            },
            |i| {
                if !inside {
                    let clipped = clip_all_to_bbox(self.islands[i], expanded, false);
                    inside = diff_pl(travel, &clipped).is_empty();
                }
            },
        );
        inside
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Extents {
    pub min: [f64; 2],
    pub max: [f64; 2],
    pub defined: bool,
}
impl Extents {
    fn merge(&mut self, p: [f64; 2]) {
        if !self.defined {
            self.min = p;
            self.max = p;
            self.defined = true;
        } else {
            for (i, v) in p.into_iter().enumerate() {
                self.min[i] = self.min[i].min(v);
                self.max[i] = self.max[i].max(v);
            }
        }
    }
    pub fn include(&mut self, b: Self) {
        if b.defined {
            self.merge(b.min);
            self.merge(b.max);
        }
    }
    pub fn extrusions(entities: &[ExtrusionEntity], scale: Scale) -> Self {
        let mut result = Self::default();
        for entity in entities {
            if let ExtrusionEntity::Collection(c) = entity {
                result.include(Self::extrusions(&c.entities, scale));
                continue;
            }
            let mut b = BoundingBox::default();
            for path in entity.paths() {
                let r = scale.scaled(0.5 * f64::from(path.width));
                for p in &path.polyline.points {
                    b.merge(Point::new(p.x - r, p.y - r));
                    b.merge(Point::new(p.x + r, p.y + r));
                }
            }
            if b.defined && b.min.x < b.max.x && b.min.y < b.max.y {
                for p in [b.min, b.max] {
                    result.merge([scale.unscaled(p.x), scale.unscaled(p.y)]);
                }
            }
        }
        result
    }
    /// Each layer contains perimeters, fills and support paths in object coordinates.
    pub fn object<'a>(
        layers: impl IntoIterator<Item = (f64, &'a [ExtrusionEntity])>,
        instances: &[Point],
        max_z: f64,
        scale: Scale,
    ) -> Self {
        let mut result = Self::default();
        for (z, entities) in layers {
            if z > max_z {
                break;
            }
            let b = Self::extrusions(entities, scale);
            if b.defined {
                for p in instances {
                    for [x, y] in [b.min, b.max] {
                        result.merge([x + scale.unscaled(p.x), y + scale.unscaled(p.y)]);
                    }
                }
            }
        }
        result
    }
    pub fn tower<'a>(
        layers: impl IntoIterator<Item = (f64, &'a [TowerMove])>,
        max_z: f64,
        origin: [f64; 2],
        angle: f64,
        rib: [f32; 2],
    ) -> Self {
        let mut result = Self::default();
        let (s, c) = (std::f64::consts::PI * angle / 180.).sin_cos();
        let [x, y] = rib.map(f64::from);
        let tx = c * x - s * y + origin[0];
        let ty = s * x + c * y + origin[1];
        for (z, path) in layers {
            if z > max_z {
                break;
            }
            result.include_path(path, |[x, y]| [c * x - s * y + tx, s * x + c * y + ty]);
        }
        result
    }
    pub fn priming<'a>(paths: impl IntoIterator<Item = &'a [TowerMove]>) -> Self {
        let mut result = Self::default();
        for path in paths {
            result.include_path(path, |p| p);
        }
        result
    }
    fn include_path(&mut self, path: &[TowerMove], map: impl Fn([f64; 2]) -> [f64; 2]) {
        for pair in path.windows(2) {
            if pair[1].width > 0. {
                let r = 0.5 * f64::from(pair[1].width);
                for p in pair {
                    let [x, y] = map(p.position.map(f64::from));
                    self.merge([x - r, y - r]);
                    self.merge([x + r, y + r]);
                }
            }
        }
    }
}
pub struct TowerMove {
    pub position: [f32; 2],
    pub width: f32,
}
