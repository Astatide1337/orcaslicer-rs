//! GLGizmoMeshBoolean.cpp. Pick source and tool within one object.
use super::*;
use orca_edit::BooleanOp;
use orca_model::{ModelObject, TriangleSelector};

#[derive(Default)]
pub(super) struct Boolean {
    pub(super) operation: usize,
    operands: [Option<usize>; 2],
    active: usize,
    pub(super) delete: [bool; 3],
}

const LABELS: [&str; 3] = ["Union", "Difference", "Intersection"];
impl Boolean {
    pub fn pick(&mut self, i: usize) {
        if self.operands[1 - self.active] != Some(i) {
            self.operands[self.active] = Some(i);
            self.active = 1 - self.active;
        }
    }
    pub fn controls(&mut self, ui: &mut Ui, o: &ModelObject) -> bool {
        ui.horizontal(|ui| {
            for (i, label) in LABELS.into_iter().enumerate() {
                ui.selectable_value(&mut self.operation, i, label);
            }
        });
        let names = if self.operation == 1 { ["Subtract from", "Subtract with"] } else { ["Part 1", "Part 2"] };
        for (i, name) in names.into_iter().enumerate() {
            ui.horizontal(|ui| {
                crate::controls::radio_value(ui, &mut self.active, i, name);
                let label = |j: usize| format!("{}   {}", j + 1, o.volumes[j].name);
                ComboBox::from_id_salt(i)
                    .selected_text(self.operands[i].map_or_else(|| "Select".into(), label))
                    .show_ui(ui, |ui| {
                        for j in 0..o.volumes.len() {
                            if self.operands[1 - i] != Some(j)
                                && crate::controls::row(ui, self.operands[i] == Some(j), label(j)).clicked()
                            {
                                self.active = i;
                                self.pick(j);
                            }
                        }
                    });
            });
        }
        if self.operation != 0 {
            crate::controls::tick(ui, &mut self.delete[self.operation], "Delete input");
        }
        ui.add_enabled(self.operands.iter().all(Option::is_some), Button::new(LABELS[self.operation])).clicked()
    }
    pub fn apply(&self, o: &mut ModelObject) -> Result<(), String> {
        let [Some(a), Some(b)] = self.operands else { return Err("Choose two parts".into()) };
        let op = [BooleanOp::Union, BooleanOp::Difference, BooleanOp::Intersection][self.operation];
        let mesh = orca_edit::boolean_volumes(&o.volumes[a], &o.volumes[b], op, crate::edit_worker::progress)?;
        if mesh.indices().is_empty() {
            return Err("Boolean result is empty".into());
        }
        let sinking = o.min_max_z().is_some_and(|z| z[0] < -0.001);
        let mut output = ModelObject::default();
        let v = output.add_volume(mesh, o.volumes[a].kind);
        v.name = format!("{} - {}", o.volumes[a].name, LABELS[self.operation].to_lowercase());
        v.config = o.volumes[a].config.clone();
        v.material_id = o.volumes[a].material_id.clone();
        for index in [a, b] {
            if index == b && self.operation == 1 {
                break;
            }
            let src = &o.volumes[index];
            let mut source = (*src.mesh).clone();
            source.transform(src.transform, false);
            for (old, new) in [
                (&src.seam_facets, &mut v.seam_facets),
                (&src.supported_facets, &mut v.supported_facets),
                (&src.fuzzy_skin_facets, &mut v.fuzzy_skin_facets),
                (&src.mmu_segmentation_facets, &mut v.mmu_segmentation_facets),
            ] {
                if !old.is_empty() {
                    *new = TriangleSelector::remap_painting(&source, old, &v.mesh, v.transform, Some(new))
                }
            }
        }
        o.volumes[a] = output.volumes.pop().unwrap();
        if self.operation == 0 || self.delete[self.operation] {
            o.volumes.remove(b);
            if let [only] = o.volumes.as_mut_slice() {
                for instance in &mut o.instances {
                    instance.transform = instance.transform.compose(only.transform);
                }
                only.transform = Transformation::default();
            }
        }
        if !sinking || o.min_max_z().is_some_and(|z| z[0] >= -0.001) {
            o.ensure_on_bed(false)
        }
        Ok(())
    }
}
