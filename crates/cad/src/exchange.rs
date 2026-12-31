//! Bodies that come from a mesh or a STEP file, and the STEP that goes out.
use crate::{Body, Result};
use glam::DVec3;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// Starts the `brep` of an imported body. The original keeps OCCT's text form there.
const MARK: &[u8] = b"orca-mesh 1\n";

/// An imported mesh and how closed it is.
pub struct Import {
    pub body: Body,
    /// Edges with one face, and edges with more than two.
    pub open: usize,
    pub tangled: usize,
}

impl Import {
    /// Welds equal points and drops triangles without area.
    pub fn new(points: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<Self> {
        let mut ids = HashMap::new();
        let mut vertices = vec![];
        let weld: Vec<u32> = points
            .iter()
            .map(|p| {
                *ids.entry(p.map(|v| (v * 1e5).round() as i64)).or_insert_with(|| {
                    vertices.push(*p);
                    vertices.len() as u32 - 1
                })
            })
            .collect();
        let mut kept = vec![];
        let mut edges: HashMap<[u32; 2], usize> = HashMap::new();
        let mut volume = 0.;
        for t in triangles {
            let Some(&[Some(a), Some(b), Some(c)]) = Some(&t.map(|i| weld.get(i as usize).copied())) else {
                return Err("The mesh names a point it does not have");
            };
            if a == b || b == c || c == a {
                continue;
            }
            let [p, q, r] = [a, b, c].map(|i| DVec3::from(vertices[i as usize]));
            volume += p.dot(q.cross(r)) / 6.;
            for (from, to) in [(a, b), (b, c), (c, a)] {
                *edges.entry([from.min(to), from.max(to)]).or_default() += 1;
            }
            kept.push([a, b, c]);
        }
        if kept.is_empty() {
            return Err("The mesh contains no triangles");
        }
        // Wound inside out: turn it.
        if volume < 0. {
            kept.iter_mut().for_each(|t| t.swap(1, 2));
        }
        let open = edges.values().filter(|&&n| n == 1).count();
        let tangled = edges.values().filter(|&&n| n > 2).count();
        let body = Body { vertices, triangles: kept, volume: volume.abs(), integrated_volume: None };
        Ok(Self { body, open, tangled })
    }

    /// What the feature stores.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = MARK.to_vec();
        out.extend((self.body.vertices.len() as u32).to_le_bytes());
        out.extend(self.body.vertices.iter().flatten().flat_map(|v| v.to_le_bytes()));
        out.extend(self.body.triangles.iter().flatten().flat_map(|v| v.to_le_bytes()));
        out
    }

    pub fn read(bytes: &[u8]) -> Result<Self> {
        const BAD: &str = "Unsupported CAD operation";
        let rest = bytes.strip_prefix(MARK).ok_or(BAD)?;
        let (count, rest) = rest.split_first_chunk::<4>().ok_or(BAD)?;
        let size = (u32::from_le_bytes(*count) as usize).checked_mul(24).filter(|&n| n <= rest.len()).ok_or(BAD)?;
        let (points, triangles) = rest.split_at(size);
        let points: Vec<[f64; 3]> = points
            .chunks_exact(24)
            .map(|p| std::array::from_fn(|k| f64::from_le_bytes(std::array::from_fn(|b| p[8 * k + b]))))
            .collect();
        let triangles: Vec<[u32; 3]> = triangles
            .chunks_exact(12)
            .map(|t| std::array::from_fn(|k| u32::from_le_bytes(std::array::from_fn(|b| t[4 * k + b]))))
            .collect();
        Self::new(&points, &triangles)
    }
}

/// A STEP file of flat faces, one per triangle, in millimetres.
pub fn step_text(bodies: &[Body]) -> String {
    let mut out = String::new();
    let mut last = 0;
    let mut add = |text: String| {
        last += 1;
        // Writing to a String cannot fail.
        let _ = writeln!(out, "#{last}={text};");
        last
    };
    let list = |ids: &[usize]| ids.iter().map(|i| format!("#{i}")).collect::<Vec<_>>().join(",");
    let app = add("APPLICATION_CONTEXT('automotive design')".into());
    let product_context = add(format!("PRODUCT_CONTEXT('',#{app},'mechanical')"));
    let definition_context = add(format!("PRODUCT_DEFINITION_CONTEXT('part definition',#{app},'design')"));
    let mm = add("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))".into());
    let rad = add("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))".into());
    let sr = add("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())".into());
    let tolerance = add(format!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-6),#{mm},'','')"));
    let space = add(format!(
        "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{tolerance}))\
         GLOBAL_UNIT_ASSIGNED_CONTEXT((#{mm},#{rad},#{sr}))REPRESENTATION_CONTEXT('',''))"
    ));
    let triple = |p: DVec3| format!("({:.9},{:.9},{:.9})", p.x, p.y, p.z);
    for (n, body) in bodies.iter().enumerate() {
        let points: Vec<usize> =
            body.vertices.iter().map(|&p| add(format!("CARTESIAN_POINT('',{})", triple(p.into())))).collect();
        let mut faces = vec![];
        let mut seen = HashSet::new();
        for t in &body.triangles {
            let [a, b, c] = t.map(|i| DVec3::from(body.vertices[i as usize]));
            let Some(normal) = (b - a).cross(c - a).try_normalize() else { continue };
            if !seen.insert(*t) {
                continue;
            }
            let ids = t.map(|i| points[i as usize]);
            let ring = add(format!("POLY_LOOP('',({}))", list(&ids)));
            let bound = add(format!("FACE_OUTER_BOUND('',#{ring},.T.)"));
            let z = add(format!("DIRECTION('',{})", triple(normal)));
            let x = add(format!("DIRECTION('',{})", triple((b - a).normalize())));
            let at = add(format!("AXIS2_PLACEMENT_3D('',#{},#{z},#{x})", ids[0]));
            let plane = add(format!("PLANE('',#{at})"));
            faces.push(add(format!("FACE_SURFACE('',(#{bound}),#{plane},.T.)")));
        }
        let name = format!("Body {}", n + 1);
        let shell = add(format!("CLOSED_SHELL('',({}))", list(&faces)));
        let solid = add(format!("FACETED_BREP('{name}',#{shell})"));
        let shape = add(format!("FACETED_BREP_SHAPE_REPRESENTATION('{name}',(#{solid}),#{space})"));
        let product = add(format!("PRODUCT('{name}','{name}','',(#{product_context}))"));
        let formation = add(format!("PRODUCT_DEFINITION_FORMATION('','',#{product})"));
        let definition = add(format!("PRODUCT_DEFINITION('design','',#{formation},#{definition_context})"));
        let of = add(format!("PRODUCT_DEFINITION_SHAPE('','',#{definition})"));
        add(format!("SHAPE_DEFINITION_REPRESENTATION(#{of},#{shape})"));
    }
    format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n{out}ENDSEC;\nEND-ISO-10303-21;\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mesh_is_stored_and_read_back() {
        let points = [[0., 0., 0.], [10., 0., 0.], [0., 10., 0.], [0., 0., 10.]];
        // Wound inside out, with one point given twice.
        let points = [&points[..], &[[0., 0., 0.]]].concat();
        let import = Import::new(&points, &[[0, 1, 2], [4, 3, 1], [0, 2, 3], [1, 3, 2]]).unwrap();
        assert_eq!((import.body.vertices.len(), import.open, import.tangled), (4, 0, 0));
        assert!((import.body.volume - 1000. / 6.).abs() < 1e-9);
        let again = Import::read(&import.bytes()).unwrap();
        assert_eq!((again.body.vertices, again.body.triangles), (import.body.vertices, import.body.triangles));
        assert!(Import::read(b"DBRep_DrawableShape").is_err());
        assert_eq!(Import::new(&points, &[[0, 1, 2]]).unwrap().open, 3);
    }
}
