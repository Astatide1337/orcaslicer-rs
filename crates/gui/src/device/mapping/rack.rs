//! Device-side nozzle selection for the Send print job dialog.
use super::*;
use orca_device::{MappingFilament, Nozzle, PhysicalNozzle, RackFlushData, RackMappingRequest};
use std::time::{Duration, Instant};

pub(super) struct Rack {
    logical: BTreeMap<i32, LogicalNozzle>,
    volume: Vec<Vec<Vec<f32>>>,
    request: Option<(RackMappingRequest, Option<i32>, Instant)>,
}

impl Rack {
    fn groups(&self, filament: &PlateFilament) -> Vec<LogicalNozzle> {
        filament.nozzles.iter().filter_map(|n| self.logical.get(&n.group).cloned()).collect()
    }

    pub(super) fn new(
        logical: impl Iterator<Item = LogicalNozzle>,
        config: &orca_config::DynamicConfig,
        count: usize,
    ) -> Self {
        let mut volume = Vec::new();
        let values = config.floats("flush_volumes_matrix").unwrap_or_default();
        let multipliers = config
            .get("prime_volume_mode")
            .and_then(|v| v.serialize().ok())
            .filter(|mode| mode == "Fast")
            .and_then(|_| config.floats("flush_multiplier_fast"))
            .or_else(|| config.floats("flush_multiplier"))
            .unwrap_or_default();
        if count != 0 {
            for (i, head) in values.chunks_exact(count * count).enumerate() {
                let factor = multipliers.get(i).copied().unwrap_or(1.);
                volume.push(
                    head.chunks_exact(count).map(|row| row.iter().map(|v| (v * factor) as f32).collect()).collect(),
                );
            }
        }
        Self { logical: logical.map(|n| (n.group, n)).collect(), volume, request: None }
    }

    pub(super) fn choose(
        &self,
        ui: &mut Ui,
        cat: &Language,
        status: &MachineStatus,
        filament: &PlateFilament,
        dynamic: bool,
    ) -> Option<i32> {
        let result = &status.rack_mapping;
        let positions =
            result.positions_for(filament.id as i32, &self.groups(filament), status.readiness.rack_replacement);
        let names = positions.iter().filter_map(|&p| position_name(p)).collect::<Vec<_>>().join(" ");
        let names = if names.is_empty() { "?".into() } else { names };
        let right = filament.nozzles.iter().find(|n| n.extruder == 0);
        if dynamic
            || right.is_none()
            || result.pending.is_some()
            || result.version != 0
            || !result.positions.contains_key(&(filament.id as i32))
        {
            ui.label(names).on_hover_text(cat.tr("Nozzle"));
            return None;
        }
        let right = right?;
        let mut selected = None;
        ComboBox::from_id_salt(("rack position", filament.id))
            .width(58.)
            .selected_text(names)
            .show_ui(ui, |ui| {
                for (p, nozzle) in nozzles(status).filter(|(p, _)| *p != 1) {
                    let Some(name) = position_name(p) else { continue };
                    let matches =
                        nozzle.flow == Some(right.flow) && right.diameter.parse::<f32>() == Ok(nozzle.diameter);
                    if ui.add_enabled(matches, Button::selectable(positions.contains(&p), name)).clicked() {
                        selected = Some(p);
                    }
                }
            })
            .response
            .on_hover_text(cat.tr("Nozzle"));
        selected
    }
}

fn nozzles(status: &MachineStatus) -> impl Iterator<Item = (i32, &Nozzle)> {
    status
        .readiness
        .nozzles
        .iter()
        .map(|n| (n.id, n))
        .chain(status.readiness.rack.iter().map(|n| (16 + n.id, n)))
        .filter(|(_, n)| n.diameter > 0. && (n.status >> 1) & 3 == 0)
}

fn position_name(id: i32) -> Option<String> {
    match id {
        0 => Some("R".into()),
        1 => Some("L".into()),
        16.. => Some(format!("R{}", id - 15)),
        _ => None,
    }
}

fn physical_nozzles(status: &MachineStatus) -> Vec<PhysicalNozzle> {
    nozzles(status)
        .map(|(position, n)| PhysicalNozzle {
            position,
            diameter: n.diameter.to_string(),
            flow: match n.flow {
                Some(NozzleFlow::Standard) => "Standard",
                Some(NozzleFlow::HighFlow) => "High Flow",
                Some(NozzleFlow::TpuHighFlow) => "TPU High Flow",
                Some(NozzleFlow::E3dHighFlow) => "E3D High Flow",
                None => "",
            }
            .into(),
            wear: n.wear,
            category: n.rack_material.clone(),
            color: n.rack_color.clone(),
        })
        .collect()
}

impl Dialog {
    pub(super) fn needs_rack(&self, status: &MachineStatus) -> bool {
        status.supports_nozzle_rack && (self.switch.0 || self.rack.logical.values().any(|nozzle| nozzle.extruder == 1))
    }

    pub(super) fn rack_ready(&self, status: &MachineStatus) -> bool {
        let table = &status.rack_mapping;
        !self.needs_rack(status)
            || self.rack.request.is_some()
                && table.pending.is_none()
                && table.errno == 0
                && !matches!(table.result.as_str(), "failed" | "fail")
                && table.raw_positions.as_ref().is_some_and(|p| !p.is_empty())
                && table.version == i32::from(self.switch.0)
    }

    fn rack_request(&self, status: &MachineStatus) -> Option<RackMappingRequest> {
        if !self.needs_rack(status)
            || !self.supports_scope()
            || status.nozzle_rack.reading_count != 0
            || !matches!(status.print_state.as_str(), "IDLE" | "FINISH" | "FAILED")
        {
            return None;
        }
        if self.switch.0 {
            return status
                .has_filament_track_switch
                .then(|| RackMappingRequest::Dynamic(self.rack.logical.values().cloned().collect()));
        }
        let filaments = self
            .filaments
            .iter()
            .enumerate()
            .map(|(i, filament)| {
                let tray = self.mapped(i)?;
                Some(MappingFilament {
                    id: filament.id.try_into().ok()?,
                    ams: tray.ams.try_into().ok()?,
                    slot: tray.slot.try_into().ok()?,
                    category: filament.filament_id.clone(),
                    color: tray.color.clone(),
                    nozzles: self.rack.groups(filament),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let sequence = self
            .sequence
            .iter()
            .flat_map(|sequence| sequence.changes())
            .filter_map(|id| u8::try_from(id).ok())
            .collect();
        Some(RackMappingRequest::Static {
            sequence,
            filaments,
            inventory: physical_nozzles(status),
            calibration: self.steps[Step::Flow as usize] as i32,
            pa_value: i32::from(
                !status.readiness.shares_pressure_advance || self.steps[Step::SharedValue as usize] != Choice::On,
            ),
        })
    }

    pub(in crate::device) fn sync_rack(
        &mut self,
        ctx: &Context,
        device: &mut Device,
        link: &mut LanSession,
        sequence: &mut i32,
    ) -> Result<(), String> {
        const INTERVAL: Duration = Duration::from_secs(10);
        let status = &mut device.status;
        let Some(request) = self.rack_request(status) else {
            if self.rack.request.take().is_some() {
                status.rack_mapping.clear();
            }
            return Ok(());
        };
        let replacement = status.readiness.rack_replacement;
        let same = self.rack.request.as_ref().filter(|(previous, old, _)| previous == &request && *old == replacement);
        if let Some((_, _, time)) = same {
            if status.rack_mapping.pending.is_none() {
                if status.rack_mapping.base_weight.is_none() && self.rack_ready(status) {
                    status.rack_mapping.base_weight = self.flush_weight(status);
                }
                return Ok(());
            }
            if let Some(delay) = INTERVAL.checked_sub(time.elapsed()) {
                ctx.request_repaint_after(delay);
                return Ok(());
            }
        }
        let sent =
            device.request_rack_mapping(link, sequence, request.clone(), replacement).map_err(|e| format!("{e:?}"))?;
        if sent {
            self.rack.request = Some((request, replacement, Instant::now()));
            ctx.request_repaint_after(INTERVAL);
        }
        Ok(())
    }

    fn flush_weight(&self, status: &MachineStatus) -> Option<f32> {
        let groups = self.filaments.iter().map(|f| (f.id as i32, self.rack.groups(f))).collect();
        let positions = nozzles(status).map(|(pos, _)| (pos, usize::from(pos != 1))).collect();
        let changes: Vec<_> = self.sequence.as_ref()?.changes().filter_map(|id| i32::try_from(id).ok()).collect();
        status.rack_mapping.flush_weight(&RackFlushData {
            changes: &changes,
            groups: &groups,
            nozzles: &positions,
            volume: &self.rack.volume,
            replacement: status.readiness.rack_replacement,
        })
    }

    pub(in crate::device) fn set_rack_position(&self, status: &mut MachineStatus, filament: i32, position: i32) {
        // A manual static mapping changes only one array entry. Preserve the printer's encoding for a replacement hotend.
        let replacement = status.readiness.rack_replacement;
        let position = if position == 0 { replacement.unwrap_or(0) } else { position };
        let Some(mapping) = status.rack_mapping.raw_positions.as_mut() else { return };
        let Some(value) = usize::try_from(filament).ok().and_then(|i| mapping.get_mut(i)) else { return };
        *value = position;
        status.rack_mapping.positions.insert(filament, position);
        status.rack_mapping.current_weight = self.flush_weight(status);
    }
}
