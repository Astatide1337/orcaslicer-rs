//! Plater::export_stl, mesh_to_export_fff_no_boolean: an object's parts as one mesh, without its negative volumes.
use crate::boolean::combine_apart;
use crate::{BooleanBackend, BooleanOp, boolean_mesh, cgal_copy};
use orca_mesh::IndexedTriangleSet as Mesh;
use orca_model::{ModelObject, ModelVolume, ModelVolumeType};

/// A volume in the object's place, in the separate shells that model_to_csgmesh makes of it.
fn shells(v: &ModelVolume) -> Vec<Mesh> {
    let shells = if v.mesh.is_splittable() { v.mesh.split() } else { vec![(*v.mesh).clone()] };
    shells
        .into_iter()
        .map(|mut mesh| {
            mesh.transform_f32(v.transform);
            mesh
        })
        .collect()
}

fn combine(a: Mesh, mut b: Mesh, op: BooleanOp) -> Result<Mesh, &'static str> {
    // CGAL copies the faces a union brings in starting at their last corner when it copies them into an empty mesh.
    if matches!(op, BooleanOp::Union) {
        let turn = usize::from(a.indices().is_empty());
        let mut faces = b.indices().to_vec();
        faces.iter_mut().for_each(|f| f.rotate_right(turn));
        b = Mesh::new(b.vertices().to_vec(), faces).map_err(|_| "invalid boolean operand")?;
    }
    if a.indices().is_empty() {
        // CGAL copies the other operand into an empty mesh, and takes nothing away from one.
        return match op {
            BooleanOp::Union => cgal_copy(&b),
            _ => Ok(a),
        };
    }
    if let Some(mesh) = combine_apart(&a, &b, op) {
        return Ok(mesh);
    }
    boolean_mesh(&a, &b, op, BooleanBackend::Cgal, |_, _| true)
        .or_else(|_| boolean_mesh(&a, &b, op, BooleanBackend::Mcut, |_, _| true))
}

/// The mesh, and whether the negative volumes could not be taken away, which leaves the positive parts only.
pub fn export_mesh(o: &ModelObject) -> (Mesh, bool) {
    let parts: Vec<_> =
        o.volumes.iter().filter(|v| v.is_model_part() || v.kind == ModelVolumeType::NegativeVolume).collect();
    let mut positive = Mesh::default();
    for v in o.volumes.iter().filter(|v| v.is_model_part()) {
        shells(v).iter().for_each(|s| positive.merge(s));
    }
    if parts.iter().all(|v| v.is_model_part()) {
        return (positive, false);
    }
    // An open mesh does not bound a volume.
    let open = |v: &&ModelVolume| orca_mesh::TriangleMesh::new((*v.mesh).clone()).stats().open_edges > 0;
    let subtracted = if parts.iter().any(open) {
        Err("open mesh")
    } else {
        parts.iter().try_fold(Mesh::default(), |mesh, v| {
            let op = if v.is_model_part() { BooleanOp::Union } else { BooleanOp::Difference };
            let mut shells = shells(v);
            // A splittable volume's shells are united on their own first.
            let group = match shells.len() {
                1 => shells.remove(0),
                _ => shells.into_iter().try_fold(Mesh::default(), |g, s| combine(g, s, BooleanOp::Union))?,
            };
            combine(mesh, group, op)
        })
    };
    match subtracted {
        Ok(mesh) if !mesh.indices().is_empty() => (mesh, false),
        _ => {
            let mut mesh = Mesh::default();
            for v in o.volumes.iter().filter(|v| v.is_model_part()) {
                let mut m = (*v.mesh).clone();
                m.transform(v.transform, true);
                mesh.merge(&m);
            }
            (mesh, true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(o: &mut ModelObject, side: f64, at: f32, kind: ModelVolumeType) {
        let mut mesh = orca_mesh::its_make_cube(side, side, side);
        mesh.translate([at; 3]);
        o.add_volume(mesh, kind);
    }
    #[test]
    fn negative_volumes_are_taken_away_or_reported() {
        let mut o = ModelObject::default();
        add(&mut o, 20., 0., ModelVolumeType::ModelPart);
        add(&mut o, 2., 2., ModelVolumeType::NegativeVolume);
        add(&mut o, 2., 8., ModelVolumeType::NegativeVolume);
        let (mesh, failed) = export_mesh(&o);
        assert_eq!((mesh.indices().len(), failed), (36, false));
        assert!((orca_mesh::TriangleMesh::new(mesh).stats().volume - 7984.).abs() < 1e-2);
        let mut open = (*o.volumes[1].mesh).clone();
        open = orca_mesh::IndexedTriangleSet::new(open.vertices().to_vec(), open.indices()[1..].to_vec()).unwrap();
        o.volumes[1].mesh = std::sync::Arc::new(open);
        let (mesh, failed) = export_mesh(&o);
        assert_eq!((mesh.indices(), failed), (o.volumes[0].mesh.indices(), true));
    }
}
