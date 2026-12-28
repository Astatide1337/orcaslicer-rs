//! A whole prime tower, from the priming lines to the last purge: the calls that `Print::_make_wipe_tower` makes on
//! `WipeTower` and `WipeTower2`.
use super::*;

/// A change from one filament to another while the tower prints. Volumes are in mm³.
#[derive(Clone, Copy, Debug)]
pub struct PlannedChange {
    pub old: usize,
    pub new: usize,
    /// Primed on the tower when the change also changes the extruder, or on every change of a Type2 tower.
    pub wipe: f32,
    /// Primed on the tower when only the nozzle of an extruder changes. Type1 alone uses it.
    pub wipe_nozzle_change: f32,
    /// Purged into the tower. Type1 alone uses it.
    pub purge: f32,
}

/// A layer that has a part of the tower. Several layers of the print can share its height.
#[derive(Clone, Debug)]
pub struct PlannedLayer {
    pub z: f32,
    pub height: f32,
    /// The filament that arrives from the layer below.
    pub arriving: usize,
    pub changes: Vec<PlannedChange>,
}

pub struct TowerRequest<'a> {
    pub config: &'a DynamicConfig,
    pub scale: Scale,
    pub plate: usize,
    pub origin: [f64; 3],
    /// What the tool ordering says is printed first.
    pub first: usize,
    /// All filaments in the order in which the ordering has them, and so the order of priming.
    pub filaments: &'a [usize],
    /// The filaments of the layers with a tower, in ascending order. Type1 alone uses it.
    pub used: &'a [usize],
    /// The height of the first layer of the skirt, at which priming takes place.
    pub prime_height: f32,
    pub layers: &'a [PlannedLayer],
    /// The top of the last layer of the ordering, and whether that layer still needs the tower.
    pub top: f64,
    pub reaches_top: bool,
    /// The layer height of the first object.
    pub layer_height: f64,
    pub has_tpu: bool,
    /// The area that every extruder reaches.
    pub shared_bed: &'a [Polygon],
}

#[derive(Debug, Default)]
pub struct TowerData {
    pub priming: Vec<ToolChangeResult>,
    pub layers: Vec<Vec<ToolChangeResult>>,
    pub final_purge: Option<ToolChangeResult>,
    /// The length of each filament, with the last purge but without priming.
    pub used: Vec<f32>,
    pub changes: usize,
    pub width: f32,
    pub depth: f32,
    pub height: f32,
    pub brim: f32,
    pub rib_offset: [f32; 2],
    pub rib_width: f32,
    pub rib_length: f32,
    /// The first layer with its brim, before the tower gets its place: minimum and maximum.
    pub bounds: [[f64; 2]; 2],
    /// `WipeTowerMeshData::bottom`.
    pub footprint: Polygon,
    pub depths: Vec<(f32, f32)>,
    /// The paths of the outer wall by height. Type1 alone has them.
    pub walls: Vec<(f32, Vec<Vec<Point>>)>,
}

/// Generates the tower that the settings ask for.
pub fn build(request: &TowerRequest<'_>) -> Result<TowerData, &'static str> {
    let _ = request;
    Err("prime towers")
}
