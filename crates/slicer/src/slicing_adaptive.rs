//! SlicingAdaptive.cpp: layer heights from the slope of the surface, after
//! Wasserfall, Hendrich, Zhang: Adaptive Slicing for the FDM Process Revisited (2017).
use crate::slicing::{SlicingParameters, lerp};
use orca_geometry::EPSILON;
use orca_mesh::TriangleMesh;
use orca_model::ModelObject;

struct FaceZ {
    span: [f32; 2],
    /// Cosine and sine of the angle between the normal and the vertical axis.
    n_cos: f32,
    n_sin: f32,
}

impl FaceZ {
    /// Bounds the area of the triangle between the surface and the edges of two
    /// layers, clamped to the roughness of a vertical wall.
    fn layer_height(&self, max_deviation: f32) -> f32 {
        let height = if self.n_cos > 1e-5 {
            (1.44 * f64::from(max_deviation) * f64::from((self.n_sin / self.n_cos).sqrt())) as f32
        } else {
            f32::MAX
        };
        (max_deviation / 0.184).min(height)
    }
}

pub(crate) struct SlicingAdaptive<'a> {
    params: &'a SlicingParameters,
    faces: Vec<FaceZ>,
    /// The face where the search for the next layer starts.
    current: usize,
}

impl<'a> SlicingAdaptive<'a> {
    pub fn new(params: &'a SlicingParameters, object: &ModelObject) -> Self {
        let mut mesh = TriangleMesh::new(object.raw_mesh());
        if let Some(instance) = object.instances.first() {
            mesh.transform(instance.transform, true);
        }
        let mesh = mesh.its();
        let mut order: Vec<([f32; 2], usize)> = (0..mesh.indices().len())
            .map(|i| {
                let [a, b, c] = mesh.triangle(i).map(|v| v[2]);
                ([a.min(b).min(c), a.max(b).max(c)], i)
            })
            .collect();
        orca_clipper2::libstdcxx_sort::sort_by(&mut order, |a, b| a.0.partial_cmp(&b.0).expect("finite vertices"));
        let faces = order
            .into_iter()
            .map(|(span, i)| {
                let [x, y, z] = mesh.face_normal(i);
                FaceZ { span, n_cos: z.abs(), n_sin: (x * x + y * y).sqrt() }
            })
            .collect();
        Self { params, faces, current: 0 }
    }

    /// The height of the layer that starts at `print_z`.
    pub fn next_layer_height(&mut self, print_z: f32, quality: f32) -> f32 {
        let p = self.params;
        let min_height = p.min_layer_height as f32;
        let mut height = p.max_layer_height as f32;
        let deviation = if quality < 0.5 {
            lerp(p.min_layer_height, p.layer_height, 2. * f64::from(quality))
        } else {
            lerp(p.max_layer_height, p.layer_height, 2. * (1. - f64::from(quality)))
        } as f32;
        // Facets that only touch the bottom of the layer would give tiny heights.
        let touches = |face: &FaceZ| f64::from(face.span[1]) < f64::from(print_z) + EPSILON;

        let mut i = self.current;
        let mut found = false;
        while let Some(face) = self.faces.get(i).filter(|f| f.span[0] < print_z) {
            if face.span[1] > print_z {
                if !found {
                    found = true;
                    self.current = i;
                }
                if !touches(face) {
                    height = height.min(face.layer_height(deviation));
                }
            }
            i += 1;
        }
        height = height.max(min_height);
        if height > min_height {
            // Facets that begin inside the layer.
            while let Some(face) = self.faces.get(i).filter(|f| f.span[0] < print_z + height) {
                if !touches(face) {
                    // A facet that allows less than the distance to its lowest
                    // point starts a layer of its own.
                    height = height.min(face.layer_height(deviation).max(face.span[0] - print_z));
                }
                i += 1;
            }
            height = height.max(min_height);
        }
        height
    }
}
