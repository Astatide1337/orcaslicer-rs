//! The checks before a print is sent, from PrePrintChecker.cpp and SelectMachineDialog::update_show_status.
use std::{borrow::Cow, collections::BTreeSet};

use serde_json::Value;

use crate::{
    FilamentBlacklist, FilamentCheck, LogicalNozzle, MachineStatus, NozzleFlow, PrintOption,
    is_stringing_prone_filament,
    readiness::{Nozzle, SdCard},
    track_switch_issues,
};

/// The results that a check can have, PrintDialogStatus. Errors for the printer come first, then
/// errors for filaments, then warnings in the same order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PrintStatus {
    InUpgrading,
    TpuAtLeft,
    ModeNotFdm,
    InSystemPrinting,
    InPrinting,
    NozzleMatchInvalid,
    NozzleDataInvalid,
    NozzleTypeMismatch,
    NoMatchedHotends,
    RackFull,
    LanModeNoCard,
    NoCard,
    CardNotAvailable,
    NeedUpgrade,
    UnsupportedPrinter,
    NotSupportedPrintAll,
    NozzleMappingWaiting,
    NozzleMappingError,
    RackReading,
    TrackSwitchError,

    AmsSettingUp,
    MappingInvalid,
    MixedMapping,
    TpuAutoCalibration,
    FilamentForbidden,
    TooManyColors,

    TimelapseNoCard,
    TimelapseWarning,
    TimelapseStorageLow,
    MixedSources,
    CoolingFan,
    NozzleMappingWaste,
    TrackSwitchMismatch,
    TooFewHotends,
    UnreliableNozzle,
    NozzleDiameterMismatch,
    UnknownModel,

    CalibratedValueUnused,
    FilamentCaution,
    HotChamber,
    HotChamberCloseDoor,
    Softening,
    UnknownSoftening,
    ExternalMismatch,
    RackHardness,
    CrossExtruder,
    TpuCalibrationOn,
    TpuCalibration,
    BlobDetection,
}
impl PrintStatus {
    pub fn blocks(self) -> bool {
        self <= Self::TooManyColors
    }
    /// Shown with the filaments, not with the printer.
    pub fn about_filament(self) -> bool {
        (Self::AmsSettingUp..=Self::TooManyColors).contains(&self) || self >= Self::CalibratedValueUnused
    }
}

/// A part of a message that is translated, then filled in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Argument {
    Text(String),
    /// Translated too.
    Word(&'static str),
    /// A translated word with a size after it.
    Sized(&'static str, String),
}
impl From<String> for Argument {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}
impl From<&str> for Argument {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}

/// Sentences with the values for their placeholders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub status: PrintStatus,
    pub sentences: Vec<(Cow<'static, str>, Vec<Argument>)>,
    pub wiki: String,
}
impl Notice {
    pub fn text(&self, translate: impl Fn(&str) -> String) -> String {
        let parts = self.sentences.iter().map(|(template, arguments)| {
            let values = arguments.iter().map(|a| match a {
                Argument::Text(text) => text.clone(),
                Argument::Word(word) => translate(word),
                Argument::Sized(word, size) => translate(word) + size,
            });
            fill(&translate(template), values)
        });
        parts.collect::<Vec<_>>().join(" ")
    }
}

/// Puts values in the place of `%s`, `%d` and `%.1f`.
fn fill(template: &str, mut values: impl Iterator<Item = String>) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('%') {
        out += before;
        let end = after.find(|c: char| c.is_ascii_alphabetic());
        match end.filter(|end| after[..*end].bytes().all(|b| b.is_ascii_digit() || b == b'.')) {
            Some(end) => {
                out += &values.next().unwrap_or_default();
                rest = &after[end + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out + rest
}

/// The choice for a step before the print.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    Off,
    On,
    #[default]
    Auto,
}
impl Choice {
    pub fn name(self) -> &'static str {
        ["off", "on", "auto"][self as usize]
    }
}

/// Where a filament of the plate comes from.
#[derive(Clone, Debug, Default)]
pub struct Source {
    pub ams: i32,
    pub slot: i32,
    /// 0 is the right or only one.
    pub extruder: i32,
    /// What the printer says is in it.
    pub material: String,
    /// It has an own flow dynamics value.
    pub calibrated: bool,
}
impl Source {
    fn external(&self) -> bool {
        matches!(self.ams, 254 | 255)
    }
}

/// A filament that the plate uses.
#[derive(Clone, Debug, Default)]
pub struct PlateFilament {
    pub id: usize,
    /// Such as PLA-S, and what to show for it.
    pub material: String,
    pub shown: String,
    pub filament_id: String,
    pub name: String,
    pub vendor: String,
    pub chamber: i32,
    /// `get_required_hrc_by_filament_type`
    pub hardness: i32,
    pub nozzles: Vec<LogicalNozzle>,
    pub source: Option<Source>,
}

/// What the plate was sliced for and what is chosen for the print.
pub struct PrintCheck<'a> {
    pub status: &'a MachineStatus,
    /// The settings of the printer model, from resources/printers.
    pub model: &'a Value,
    pub printer: &'a str,
    /// The model of the preset that sliced the plate, and its settings.
    pub sliced_for: &'a str,
    pub sliced_model: &'a Value,
    /// Without mixed ones.
    pub project_filaments: usize,
    pub filaments: &'a [PlateFilament],
    /// The nozzles of the project.
    pub diameters: &'a [f64],
    /// Filaments may move between the nozzles of both sides.
    pub dynamic: bool,
    pub with_track_switch: bool,
    pub flow_calibration: Option<Choice>,
    pub timelapse: bool,
    /// Of the printer's memory instead of the card.
    pub timelapse_internal: bool,
    /// The error code of `not_generate_timelapse`
    pub timelapse_warning: Option<&'a str>,
    pub allow_abnormal_storage: bool,
    pub allow_memory_print: bool,
    pub blacklist: &'a FilamentBlacklist,
    /// Where a filament softens, by its ID.
    pub softens_at: &'a dyn Fn(&str) -> Option<i32>,
}

fn flow_name(flow: Option<NozzleFlow>) -> &'static str {
    match flow {
        Some(NozzleFlow::Standard) => "Standard",
        Some(NozzleFlow::HighFlow) => "High Flow",
        Some(NozzleFlow::TpuHighFlow) => "TPU High Flow",
        Some(NozzleFlow::E3dHighFlow) => "E3D High Flow",
        None => "Unknown",
    }
}

/// Collects the notices. An error ends the checks.
#[derive(Default)]
struct Notices(Vec<Notice>);
type Step = Result<(), ()>;
impl Notices {
    fn push(&mut self, notice: Notice) -> Step {
        let blocks = notice.status.blocks();
        if !self.0.contains(&notice) {
            self.0.push(notice);
        }
        if blocks { Err(()) } else { Ok(()) }
    }
    fn say(&mut self, status: PrintStatus, text: &'static str, arguments: Vec<Argument>) -> Step {
        self.push(Notice { status, sentences: vec![(text.into(), arguments)], wiki: String::new() })
    }
    fn both(&mut self, status: PrintStatus, first: (&'static str, Vec<Argument>), second: &'static str) -> Step {
        let sentences = vec![(first.0.into(), first.1), (second.into(), vec![])];
        self.push(Notice { status, sentences, wiki: String::new() })
    }
}

impl PrintCheck<'_> {
    /// All messages in their order. The print may start when none of them blocks it.
    pub fn run(&self) -> Vec<Notice> {
        let mut out = Notices::default();
        let checks = [Self::printer, Self::storage, Self::nozzles, Self::mapping, Self::filaments, Self::advice];
        let _ = checks.iter().try_for_each(|check| check(self, &mut out));
        out.0
    }

    fn model_flag(&self, key: &str) -> bool {
        self.model["print"][key].as_bool().unwrap_or(false)
    }
    fn listed(&self, key: &str) -> bool {
        let list = self.model[key].as_array().map_or(&[][..], Vec::as_slice);
        self.filaments.iter().any(|f| list.iter().any(|id| *id == f.filament_id.as_str()))
    }

    fn printer(&self, out: &mut Notices) -> Step {
        use PrintStatus::*;
        let (s, ready) = (self.status, &self.status.readiness);
        if s.upgrade.force_upgrade || s.upgrade.consistency_request {
            let text = "Cannot send the print job to a printer whose firmware must be updated.";
            out.say(NeedUpgrade, text, vec![])?;
        }
        if ready.mode != 1 {
            out.say(ModeNotFdm, "Cannot send a print job when the printer is not at FDM mode.", vec![])?;
        }
        let name = |model: &Value| model["display_name"].as_str().unwrap_or_default().replace("Bambu Lab ", "");
        let names = || vec![name(self.model).into(), name(self.sliced_model).into()];
        if self.printer.is_empty() || self.sliced_for.is_empty() {
            let text = "The selected printer (%s) has an unknown model, so compatibility with the print file \
                        configuration (%s) cannot be verified. Please verify the printer preset before sending.";
            out.say(UnknownModel, text, names())?;
        } else if self.printer != self.sliced_for
            && !self.model["compatible_machine"]
                .as_array()
                .is_some_and(|list| list.iter().any(|m| *m == self.sliced_for))
        {
            let text = "The selected printer (%s) is incompatible with the print file configuration (%s). Please \
                        adjust the printer preset in the prepare page or choose a compatible printer on this page.";
            out.say(UnsupportedPrinter, text, names())?;
        }
        let printing = matches!(s.print_state.as_str(), "PAUSE" | "RUNNING" | "SLICING" | "PREPARE");
        let calibrates = ready.stage != 0
            && s.job.get("gcode_file").and_then(Value::as_str).is_some_and(|f| f.contains("auto_cali_for_user"));
        if s.upgrade.is_upgrading() {
            out.say(InUpgrading, "Cannot send a print job while the printer is updating firmware.", vec![])
        } else if calibrates && printing {
            let text = "The printer is executing instructions. Please restart printing after it ends.";
            out.say(InSystemPrinting, text, vec![])
        } else if printing || ready.changing_filament {
            out.say(InPrinting, "The printer is busy with another print job.", vec![])
        } else if !self.model_flag("support_print_without_sd") && ready.card == SdCard::Missing {
            out.say(NoCard, "Insert storage or free up space before printing.", vec![])
        } else {
            Ok(())
        }
    }

    fn storage(&self, out: &mut Notices) -> Step {
        use PrintStatus::*;
        let ready = &self.status.readiness;
        if let Some(limit) = ready.color_limit().filter(|limit| self.project_filaments > *limit) {
            let text = "The current firmware supports a maximum of %s materials. You can either reduce the number of \
                        materials to %s or fewer on the Preparation Page, or try updating the firmware. If you are \
                        still restricted after the update, please wait for subsequent firmware support.";
            out.say(TooManyColors, text, vec![limit.to_string().into(), limit.to_string().into()])?;
        }
        if !self.status.lan_mode {
            return Ok(());
        }
        match ready.card {
            SdCard::Missing if !(ready.prints_from_memory && self.allow_memory_print) => {
                out.say(LanModeNoCard, "Storage needs to be inserted before printing via LAN.", vec![])
            }
            SdCard::ReadOnly => out.say(CardNotAvailable, CARD, vec![]),
            SdCard::Abnormal if !self.allow_abnormal_storage => out.say(CardNotAvailable, CARD, vec![]),
            _ => Ok(()),
        }
    }

    fn nozzles(&self, out: &mut Notices) -> Step {
        use PrintStatus::*;
        let (s, ready) = (self.status, &self.status.readiness);
        if self.listed("auto_cali_not_support_filaments") {
            match self.flow_calibration {
                Some(Choice::Auto) => out.say(
                    TpuAutoCalibration,
                    "TPU 90A/TPU 85A is too soft and does not support automatic Flow Dynamics calibration.",
                    vec![],
                )?,
                Some(Choice::On) => out.say(
                    TpuCalibrationOn,
                    "TPU 90A/TPU 85A are too soft. It is recommended to perform manual flow calibration on the \
                     'Calibration' page. If 'Dynamic Flow Calibration' is set to auto/on, the system will use the \
                     previous calibration value and skip the flow calibration process.",
                    vec![],
                )?,
                _ => {}
            }
        }
        if ready.extruder_count > 1 && self.filaments.iter().any(|f| f.source.is_none()) {
            out.say(MappingInvalid, UNMAPPED, vec![])?;
        }
        let (warning, blocker) = track_switch_issues(
            s.checks_track_switch,
            self.with_track_switch || self.dynamic,
            s.has_filament_track_switch,
            s.track_switch.ready(&s.ams_inventory),
            self.dynamic,
        );
        if let Some(issue) = warning {
            out.say(TrackSwitchMismatch, issue.message(), vec![])?;
        }
        if let Some(issue) = blocker {
            out.say(TrackSwitchError, issue.message(), vec![])?;
        }
        let rack = &s.nozzle_rack;
        if !rack.allow_print(s.supports_nozzle_rack) {
            let numbers = vec![rack.reading_index.to_string().into(), rack.reading_count.to_string().into()];
            let first = ("Refreshing information of hotends(%d/%d).", numbers);
            out.both(RackReading, first, WAIT)?;
        }
        for needed in self.needed_nozzles() {
            self.nozzle(out, needed)?;
        }
        let used: BTreeSet<_> = self.needed_nozzles().iter().map(|n| n.0).collect();
        for extruder in ready.extruders.iter().filter(|e| used.contains(&e.nozzle)) {
            let nozzle = ready.nozzles.iter().find(|n| n.id == extruder.nozzle && !n.material.is_empty());
            let Some(nozzle) = nozzle.filter(|n| !(s.supports_nozzle_rack && n.id == 0)) else { continue };
            if let Some(f) = self.filaments.iter().find(|f| f.hardness.abs() > nozzle.hardness().abs()) {
                let text = "The hardness of current material (%s) exceeds the hardness of %s(%s). Please verify the \
                            nozzle or material settings and try again.";
                let place = Argument::Word(self.nozzle_place(nozzle.id));
                out.say(NozzleTypeMismatch, text, vec![f.shown.clone().into(), place, Argument::Word(nozzle.steel())])?;
            }
        }
        Ok(())
    }

    /// `s_get_slicing_extuder_nozzles`: the extruder, the diameter and the flow, each only once.
    fn needed_nozzles(&self) -> Vec<(i32, f32, NozzleFlow)> {
        let mut list = vec![];
        for nozzle in self.filaments.iter().flat_map(|f| &f.nozzles) {
            let item = (nozzle.extruder, nozzle.diameter.parse().unwrap_or(0.), nozzle.flow);
            if !list.contains(&item) {
                list.push(item);
            }
        }
        list
    }

    fn nozzle_place(&self, id: i32) -> &'static str {
        match (self.status.readiness.extruder_count, id) {
            (2, 0) => "right nozzle",
            (2, _) => "left nozzle",
            _ => "nozzle",
        }
    }

    /// `CollectNozzles` for the right side
    fn matching(&self, diameter: f32, flow: NozzleFlow) -> Vec<&Nozzle> {
        let ready = &self.status.readiness;
        let mounted = ready.nozzles.iter().filter(|n| n.id == 0);
        let same =
            |n: &&Nozzle| !n.abnormal() && n.diameter == diameter && (!ready.knows_flow() || n.flow == Some(flow));
        mounted.chain(&ready.rack).filter(same).collect()
    }

    fn all_nozzles(&self) -> impl Iterator<Item = &Nozzle> {
        self.status.readiness.nozzles.iter().chain(&self.status.readiness.rack)
    }

    fn nozzle(&self, out: &mut Notices, (extruder, diameter, flow): (i32, f32, NozzleFlow)) -> Step {
        use PrintStatus::*;
        let (s, ready) = (self.status, &self.status.readiness);
        let mounted = ready.nozzles.iter().find(|n| n.id == extruder);
        if extruder == 0 && s.supports_nozzle_rack {
            if self.matching(diameter, flow).is_empty() {
                let advice = if s.nozzle_rack.calibration_status != 1 {
                    "Please complete the hotend rack setup and try again."
                } else if self.all_nozzles().any(|n| n.unknown() || !n.reliable()) {
                    "Please refresh the nozzle information and try again."
                } else {
                    "Please install a matching nozzle in the hotend rack, or set the corresponding printer preset \
                     while slicing."
                };
                let size = if diameter > 0. { format!(" {diameter:.1}mm") } else { String::new() };
                let text = "The printer has no nozzle matching the slicing file (%s).";
                let name = vec![Argument::Sized(flow_name(Some(flow)), size)];
                return out.both(NoMatchedHotends, (text, name), advice);
            }
            if mounted.is_some() && ready.rack.len() >= 6 {
                let text = "The toolhead and hotend rack are full. Please remove at least one hotend before printing.";
                return out.say(RackFull, text, vec![]);
            }
            return Ok(());
        }
        let unknown = Nozzle { flow: Some(NozzleFlow::Standard), ..Nozzle::default() };
        let mounted = mounted.unwrap_or(&unknown);
        if ready.knows_flow() && mounted.flow.is_none() {
            let text = "Invalid nozzle information, please refresh or manually set nozzle information.";
            out.say(NozzleDataInvalid, text, vec![])?;
        }
        let place = self.nozzle_place(extruder);
        if ready.knows_flow() && mounted.flow != Some(flow) {
            let text = "The nozzle flow setting of %s(%s) doesn't match with the slicing file(%s). Please make sure \
                        the nozzle installed matches with settings in printer, then set the corresponding printer \
                        preset while slicing.";
            let words = [place, flow_name(mounted.flow), flow_name(Some(flow))];
            out.say(NozzleMatchInvalid, text, words.map(Argument::Word).to_vec())?;
        }
        if mounted.diameter > 0. && mounted.diameter != diameter {
            let sizes = [mounted.diameter, diameter].map(|d| Argument::from(format!("{d:.1}")));
            let (text, arguments) = if ready.extruder_count == 2 {
                let text = "The %s diameter(%.1fmm) of current printer doesn't match with the slicing file (%.1fmm). \
                            Please make sure the nozzle installed matches with settings in printer, then set the \
                            corresponding printer preset when slicing.";
                (text, [Argument::Word(place)].into_iter().chain(sizes).collect())
            } else {
                let text = "The current nozzle diameter (%.1fmm) doesn't match with the slicing file (%.1fmm). \
                            Please make sure the nozzle installed matches with settings in printer, then set the \
                            corresponding printer preset when slicing.";
                (text, sizes.to_vec())
            };
            out.say(NozzleDiameterMismatch, text, arguments)?;
        }
        Ok(())
    }

    fn mapping(&self, out: &mut Notices) -> Step {
        use PrintStatus::*;
        let (s, ready) = (self.status, &self.status.readiness);
        // The older kind of mapping needs a valid choice of filaments first.
        if self.dynamic {
            self.rack_mapping(out)?;
        }
        let sources = || self.filaments.iter().filter_map(|f| f.source.as_ref());
        let external = sources().any(Source::external) || self.filaments.is_empty();
        if !self.model_flag("support_ams_ext_mix_print") && external && sources().any(|t| !t.external()) {
            out.say(MixedMapping, "Please do not mix-use the Ext with AMS.", vec![])?;
        }
        if matches!(s.ams_inventory.calibration_state & 255, 1..=4) {
            out.say(AmsSettingUp, "AMS is setting up. Please try again later.", vec![])?;
        }
        if self.filaments.is_empty() || self.filaments.iter().any(|f| f.source.is_none()) {
            out.say(MappingInvalid, UNMAPPED, vec![])?;
        }
        if !self.dynamic {
            self.rack_mapping(out)?;
        }
        if self.model_flag("support_print_check_firmware_for_tpu_left")
            && sources().any(|t| t.extruder == 1 && t.material == "TPU")
            && ready.tpu_at_left != Some(true)
        {
            let text = "Your current firmware version cannot start this print job. Please update to the latest \
                        version and try again.";
            out.say(TpuAtLeft, text, vec![])?;
        }
        Ok(())
    }

    /// What the printer answered about the nozzles of its rack.
    fn rack_mapping(&self, out: &mut Notices) -> Step {
        use PrintStatus::*;
        let result = &self.status.rack_mapping;
        if !self.status.supports_nozzle_rack {
            return Ok(());
        }
        if result.pending.is_some() {
            return out.both(NozzleMappingWaiting, ("The printer is calculating nozzle mapping.", vec![]), WAIT);
        }
        match result.result.as_str() {
            "failed" => {
                let text = "Failed to receive nozzle auto-mapping table from printer { msg: %s }. Please refresh the \
                            printer information.";
                out.say(NozzleMappingError, text, vec![result.reason.clone().into()])
            }
            "fail" => {
                let text = "The printer failed to build the nozzle auto-mapping table { code: %d }. Please refresh \
                            nozzle information.";
                out.say(NozzleMappingError, text, vec![result.errno.to_string().into()])
            }
            _ => match (result.base_weight, result.current_weight) {
                (Some(base), Some(now)) if base != -1. && now != -1. && now > base => {
                    let text = "The current nozzle mapping may produce an extra %0.2f g of waste.";
                    out.say(NozzleMappingWaste, text, vec![format!("{:.2}", now - base).into()])
                }
                _ => Ok(()),
            },
        }
    }

    /// The nozzles that print a filament. Without a rack that is the one of its extruder.
    fn mapped(&self, f: &PlateFilament) -> Vec<(i32, &Nozzle)> {
        let ready = &self.status.readiness;
        if self.diameters.len() as i32 != ready.extruder_count {
            return vec![];
        }
        let at = |id: i32| ready.nozzles.iter().find(|n| n.id == id);
        if self.status.supports_nozzle_rack {
            let mut logical = f.nozzles.clone();
            for nozzle in &mut logical {
                // The rack's fallback uses slicing order. These nozzles use the printer's IDs.
                if (0..=1).contains(&nozzle.extruder) {
                    nozzle.extruder = 1 - nozzle.extruder;
                }
            }
            let positions = self.status.rack_mapping.positions_for(f.id as i32, &logical, ready.rack_replacement);
            let find = |&p: &i32| if p < 16 { at(p) } else { ready.rack.iter().find(|n| n.id == p - 16) };
            return positions.iter().filter_map(|p| Some((*p, find(p)?))).collect();
        }
        f.nozzles.first().and_then(|n| Some((n.extruder, at(n.extruder)?))).into_iter().collect()
    }

    fn filaments(&self, out: &mut Notices) -> Step {
        for f in self.filaments {
            let Some(source) = &f.source else { continue };
            let mapped = self.mapped(f);
            let places: Vec<_> =
                if mapped.is_empty() { vec![None] } else { mapped.iter().map(|(p, n)| Some((*p, *n))).collect() };
            for place in places {
                let check = FilamentCheck {
                    model_id: self.printer.into(),
                    fila_id: f.filament_id.clone(),
                    fila_type: f.material.to_uppercase(),
                    fila_name: f.name.clone(),
                    fila_vendor: f.vendor.clone(),
                    ams_id: source.ams,
                    slot_id: source.slot,
                    has_filament_switch: self.status.has_filament_track_switch,
                    // The nozzles of the rack belong to the right extruder.
                    extruder_id: place.map(|(p, _)| if p == 1 { 1 } else { 0 }),
                    nozzle_flow: place.map(|(_, n)| flow_name(n.flow).into()),
                    nozzle_diameter: place.map(|(_, n)| n.diameter),
                    ..FilamentCheck::default()
                };
                let mut result = self.blacklist.check(&check, false);
                let mut say = |status, kind| {
                    let list = result.remove(kind).unwrap_or_default();
                    // All of a kind are listed before an error ends the checks.
                    let steps = list.into_iter().map(|n| {
                        let sentences = vec![(n.message.into(), vec![])];
                        out.push(Notice { status, sentences, wiki: n.wiki_url })
                    });
                    steps.fold(Ok(()), Result::and)
                };
                say(PrintStatus::FilamentForbidden, "prohibition")?;
                say(PrintStatus::FilamentCaution, "warning")?;
                if let Some((position, nozzle)) = place
                    && self.status.supports_nozzle_rack
                    && position != 1
                    && !nozzle.material.is_empty()
                    && f.hardness.abs() > nozzle.hardness().abs()
                {
                    let name = if position < 16 { "R".into() } else { format!("R{}", position - 15) };
                    let text = "The hardness of current material (%s) exceeds the hardness of %s(%s). It may cause \
                                nozzle wear, leading to material leakage and unstable flow. Please exercise caution \
                                when using it.";
                    let words = vec![f.material.to_uppercase().into(), name.into(), Argument::Word(nozzle.steel())];
                    out.say(PrintStatus::RackHardness, text, words)?;
                }
            }
        }
        Ok(())
    }

    fn advice(&self, out: &mut Notices) -> Step {
        use PrintStatus::*;
        let (s, ready) = (self.status, &self.status.readiness);
        let sources = || self.filaments.iter().filter_map(|f| f.source.as_ref());
        if sources().any(|a| a.external() && sources().any(|b| !b.external() && a.extruder == b.extruder)) {
            let text = "You have selected both external and AMS filaments for an extruder. You will need to manually \
                        switch the external filament during printing.";
            out.say(MixedSources, text, vec![])?;
        }
        let sides = |f| self.mapped(f).iter().map(|(p, _)| *p == 1).collect::<BTreeSet<_>>().len();
        if ready.extruder_count == 2 && self.filaments.iter().any(|f| sides(f) == 2) {
            let text = "Some filaments may switch between extruders during printing. Manual K-value calibration \
                        cannot be applied throughout the entire print, which may affect print quality. Enabling Flow \
                        Dynamics Calibration is recommended.";
            out.say(CrossExtruder, text, vec![])?;
        }
        let strings =
            |f: &PlateFilament| self.diameters.iter().any(|d| is_stringing_prone_filament(&f.filament_id, *d as f32));
        if s.print_options.visible(PrintOption::SmartBlob, self.model)
            && s.print_options.value(PrintOption::SmartBlob) != 2
            && self.filaments.iter().any(strings)
        {
            let text = "There is stringing-prone filament in this file. For best print quality, we recommend \
                        switching nozzle clumping detection to Auto mode.";
            out.say(BlobDetection, text, vec![])?;
        }
        if self.flow_calibration.is_some_and(|c| c != Choice::Off) && self.listed("auto_on_cali_warning_tpu_filaments")
        {
            let text = "If 'Dynamic Flow Calibration' is set to Auto/On, the system will use the manual calibration \
                        value or the default value and skip the flow calibration process. You can perform a manual \
                        flow calibration for TPU filament on the 'Calibration' page.";
            out.say(TpuCalibration, text, vec![])?;
        }
        self.timelapse(out)?;
        let differs = |f: &&PlateFilament| f.source.as_ref().is_some_and(|t| t.external() && t.material != f.material);
        if self.filaments.iter().any(|f| differs(&f)) {
            let text = "The type of external filament is unknown or does not match with the filament type in the \
                        slicing file. Please make sure you have installed the correct filament in the external spool.";
            out.say(ExternalMismatch, text, vec![])?;
        }
        if self.flow_calibration == Some(Choice::Auto) && sources().any(|t| t.calibrated) {
            let text = "Set dynamic flow calibration to 'OFF' to enable custom dynamic flow value.";
            out.say(CalibratedValueUnused, text, vec![])?;
        }
        self.heat(out)?;
        self.rack_advice(out)
    }

    fn timelapse(&self, out: &mut Notices) -> Step {
        use PrintStatus::*;
        let ready = &self.status.readiness;
        if self.timelapse && ready.card == SdCard::Missing && !ready.timelapse_kit && !ready.internal_timelapse {
            out.say(TimelapseNoCard, "Storage needs to be inserted to record timelapse.", vec![])?;
        } else if let Some(code) = self.timelapse_warning {
            let text = match code {
                "10014001" => {
                    "When spiral vase mode is enabled, machines with I3 structure will not generate timelapse videos."
                }
                _ => "The current printer does not support timelapse in Traditional Mode when printing By-Object.",
            };
            out.say(TimelapseWarning, text, vec![])?;
        }
        let place = if self.timelapse_internal { ("internal", "Internal") } else { ("external", "External") };
        if self.timelapse && ready.internal_timelapse && self.status.storage.timelapse_storage_low(place.0) {
            let text = "%s space less than 20MB. Timelapse may not save properly. You can turn it off or";
            out.say(TimelapseStorageLow, text, vec![Argument::Word(place.1)])?;
        }
        Ok(())
    }

    fn heat(&self, out: &mut Notices) -> Step {
        use PrintStatus::*;
        let ready = &self.status.readiness;
        let hot: BTreeSet<_> = self.filaments.iter().filter(|f| f.chamber >= 40).map(|f| f.shown.as_str()).collect();
        if !hot.is_empty() {
            let names = vec![hot.into_iter().collect::<Vec<_>>().join(", ").into()];
            if self.model_flag("support_chamber") {
                let text = "[ %s ] requires printing in a high-temperature environment. Please close the door.";
                out.say(HotChamberCloseDoor, text, names)?;
            } else {
                out.say(HotChamber, "[ %s ] requires printing in a high-temperature environment.", names)?;
            }
        }
        let (mut soft, mut unknown) = (BTreeSet::new(), BTreeSet::new());
        for extruder in ready.extruders.iter().filter(|e| e.has_filament) {
            let id = extruder.slot.map_or(String::new(), |(ams, slot)| self.status.filament_at(ams, slot));
            let limit = (self.softens_at)(&id);
            // 43 °C is the lowest one of the known filaments.
            if self.filaments.iter().any(|f| limit.unwrap_or(43) - f.chamber <= 5) {
                if limit.is_some() { &mut soft } else { &mut unknown }.insert(extruder.id);
            }
        }
        let place = |ids: &BTreeSet<i32>| {
            vec![match (ready.extruder_count, ids.len(), ids.contains(&0)) {
                (1, ..) => Argument::Word("extruder"),
                (2, 2, _) => Argument::Word("both extruders"),
                (2, 1, true) => Argument::Word("right extruder"),
                (2, 1, false) => Argument::Word("left extruder"),
                _ => Argument::from(""),
            }]
        };
        if !soft.is_empty() {
            out.say(Softening, "The filament on %s may soften. Please unload.", place(&soft))?;
        }
        if !unknown.is_empty() {
            let text = "The filament on %s is unknown and may soften. Please set filament.";
            out.say(UnknownSoftening, text, place(&unknown))?;
        }
        let cold = |f: &PlateFilament| (self.softens_at)(&f.filament_id).is_some_and(|limit| limit <= 50);
        if self.model_flag("support_print_check_extension_fan_f000_mounted")
            && ready.fan_missing
            && self.filaments.iter().any(cold)
        {
            let text = "Install toolhead enhanced cooling fan to prevent filament softening.";
            let sentences = vec![(text.into(), vec![])];
            out.push(Notice { status: CoolingFan, sentences, wiki: "https://www.orcaslicer.com/wiki/".into() })?;
        }
        Ok(())
    }

    /// `CheckWarningRackStatus`
    fn rack_advice(&self, out: &mut Notices) -> Step {
        use PrintStatus::*;
        if !self.status.supports_nozzle_rack {
            return Ok(());
        }
        let groups: BTreeSet<_> =
            self.filaments.iter().flat_map(|f| &f.nozzles).filter(|n| n.extruder == 0).map(|n| n.group).collect();
        let kind = |group: &i32| {
            let nozzle = self.filaments.iter().flat_map(|f| &f.nozzles).find(|n| n.group == *group)?;
            Some((nozzle.diameter.parse::<f32>().ok()?, nozzle.flow))
        };
        for (_, diameter, flow) in self.needed_nozzles().into_iter().filter(|n| n.0 == 0) {
            let needed = groups.iter().filter(|g| kind(g) == Some((diameter, flow))).count();
            let installed = self.matching(diameter, flow);
            if needed > installed.len() {
                let advice = if self.status.nozzle_rack.calibration_status != 1 {
                    "Please complete the hotend rack setup and try again."
                } else if self.all_nozzles().any(Nozzle::unknown) {
                    "Please refresh the nozzle information and try again."
                } else {
                    "Please re-slice to avoid filament waste."
                };
                let first = ("There are not enough available hotends currently.", vec![]);
                return out.both(TooFewHotends, first, advice);
            }
            let reliable = installed.iter().filter(|n| n.reliable()).count();
            if needed > reliable && self.all_nozzles().any(|n| !n.reliable()) {
                let first = ("The reported hotend information may be unreliable.", vec![]);
                out.both(UnreliableNozzle, first, "Please refresh the nozzle information and try again.")?;
            }
        }
        Ok(())
    }
}

const CARD: &str = "Storage is in abnormal state or is in read-only mode.";
const WAIT: &str = "Please wait a moment...";
const UNMAPPED: &str =
    "Not all filaments used in slicing are mapped to the printer. Please check the mapping of filaments.";

#[cfg(test)]
mod tests;
