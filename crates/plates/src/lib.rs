//! Headless PartPlate and BuildVolume for the OrcaSlicer CLI.
mod arrangement;
pub use arrangement::*;
mod circle;
pub use circle::enclosing;
mod imex;
mod list;
mod plate;
mod settings;
pub use settings::other_layers_print_sequence;
mod tower;
mod volume;
mod window;

pub use list::*;
use orca_geometry::{BoundingBoxf3 as Box3, EPSILON};
pub use orca_model::PrintVolumeState;
use orca_model::{Model, ModelInstance, ModelObject};
pub use plate::*;
pub use tower::*;
pub use volume::*;
pub use window::*;
pub type Key = (usize, usize);
pub type Result<T> = std::result::Result<T, String>;

fn lookup(m: &Model, (o, i): Key) -> Result<(&ModelObject, &ModelInstance)> {
    let obj = m.objects.get(o).ok_or("invalid object")?;
    Ok((obj, obj.instances.get(i).ok_or("invalid instance")?))
}
fn bounds(m: &Model, k: Key) -> Result<Box3> {
    let (o, i) = lookup(m, k)?;
    o.instance_convex_hull_bounding_box(i, false).map_err(|_| "convex hull merge required".into())
}

impl BuildVolume {
    /// ModelInstance::calc_print_volume_state (Model.cpp).
    pub fn calc_print_volume_state(&self, o: &ModelObject, i: &ModelInstance) -> Result<PrintVolumeState> {
        let mut mask = 0;
        let mut bed = self.bbox;
        bed.offset(EPSILON);
        for v in o.volumes.iter().filter(|v| v.is_model_part()) {
            let hull = v.convex_hull().map_err(|_| "convex hull merge required")?;
            let (lo, hi) = hull.bounds();
            if (0..3).any(|j| lo[j] == hi[j]) {
                continue;
            }
            let t = i.transform.compose(v.transform);
            let mut b = Box3::default();
            for &p in hull.vertices() {
                b.merge(t.transform_point(p.map(f64::from)))
            }
            let state = if (0..2).any(|j| b.min[j] > bed.max[j] || b.max[j] < bed.min[j]) {
                ObjectState::Outside
            } else if self.kind == BuildVolumeType::Rectangle {
                self.volume_state_bbox(b, true)
            } else {
                self.object_state(&v.mesh, t, true, true)
            };
            mask |= match state {
                ObjectState::Inside => 1,
                ObjectState::Outside => 2,
                ObjectState::Below => 0,
                _ => 3,
            };
        }
        Ok(match mask {
            1 => PrintVolumeState::Inside,
            3 => PrintVolumeState::PartlyOutside,
            _ => PrintVolumeState::FullyOutside,
        })
    }
    pub fn update_instances_print_volume_state(&self, o: &mut ModelObject) -> Result<usize> {
        let mut count = 0;
        for j in 0..o.instances.len() {
            let state = self.calc_print_volume_state(o, &o.instances[j])?;
            o.instances[j].print_volume_state = state;
            count += usize::from(state == PrintVolumeState::Inside);
        }
        Ok(count)
    }
    pub fn update_print_volume_state(&self, m: &mut Model) -> Result<usize> {
        m.objects.iter_mut().map(|o| self.update_instances_print_volume_state(o)).sum()
    }
}
