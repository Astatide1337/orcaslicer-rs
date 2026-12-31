//! `GCodeViewer::load_shells`: the see-through objects behind the toolpaths.
use crate::{
    render::{Filaments, MAX_SLOTS},
    scene::Scene,
};
use glam::Vec3;
use orca_gcode_viewer::render::Shell;
use orca_model::TriangleSelector;

/// The parts on a plate, from its corner, in the colours of their filaments.
pub fn build(scene: &Scene, plate: usize) -> Vec<Shell> {
    let bed = &scene.plates.plates[plate];
    let corner = bed.origin.map(|x| x as f32);
    let colors = Filaments::new(scene);
    let rafts = rafts(scene);
    let mut shells = vec![];
    for (o, i) in bed.instances() {
        let object = &scene.model.objects[o];
        let instance = &object.instances[i];
        if !object.printable || !instance.printable {
            continue;
        }
        let lift = rafts.iter().find(|r| r.0 == object.id).map_or(0., |r| r.1);
        let from = Vec3::from_array(corner) - Vec3::Z * lift as f32;
        let place = instance.matrix(false);
        for part in object.volumes.iter().filter(|v| v.is_model_part()) {
            let slot = part.extruder_id(&object.config);
            let mut add = |mut mesh: orca_mesh::IndexedTriangleSet, color: [f32; 4]| {
                mesh.transform(place.compose(part.transform), true);
                let color = [color[0], color[1], color[2]];
                shells.extend(mesh.indices().iter().map(|f| -> Shell {
                    let [a, b, c] = f.map(|j| (Vec3::from(mesh.vertices()[j]) - from).to_array());
                    [a, b, c, color]
                }));
            };
            let paint = &part.mmu_segmentation_facets;
            if paint.is_empty() {
                add((*part.mesh).clone(), colors.plain(slot));
                continue;
            }
            let selector = TriangleSelector::new(&part.mesh, paint);
            for state in (0..=MAX_SLOTS).filter(|&s| s == 0 || paint.uses_state(s)) {
                let color = if state == 0 { colors.of(slot) } else { colors.of(state.into()) };
                add(selector.get_facets(state), color);
            }
        }
    }
    shells
}

/// How far a raft lifts each object.
fn rafts(scene: &Scene) -> Vec<(orca_model::ObjectId, f64)> {
    let raft = |c: &orca_config::DynamicConfig| c.int("raft_layers").is_some_and(|n| n > 0);
    if !raft(&scene.config) && !scene.model.objects.iter().any(|o| raft(&o.config)) {
        return vec![];
    }
    let mut print = orca_slicer::print::Print::default();
    if print.apply(scene.model.clone(), scene.config.clone()).is_err() {
        return vec![];
    }
    print.objects.iter().map(|o| (o.model.id, o.slicing.object_print_z_min)).collect()
}
