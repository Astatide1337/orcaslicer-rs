use super::*;
use serde_json::json;

const READY: &str = "Not all filaments";

struct Bench {
    status: MachineStatus,
    model: Value,
    filaments: Vec<PlateFilament>,
    flow: Option<Choice>,
    blacklist: FilamentBlacklist,
}
fn nozzle(extruder: i32, diameter: &str, flow: NozzleFlow) -> LogicalNozzle {
    LogicalNozzle { group: extruder, extruder, diameter: diameter.into(), flow }
}
fn filament(material: &str, ams: i32) -> PlateFilament {
    PlateFilament {
        material: material.into(),
        shown: material.into(),
        filament_id: "GFA00".into(),
        nozzles: vec![nozzle(0, "0.4", NozzleFlow::Standard)],
        source: Some(Source { ams, material: material.into(), ..Source::default() }),
        ..PlateFilament::default()
    }
}
impl Bench {
    fn new(report: Value) -> Self {
        let mut print = json!({"command":"push_status","gcode_state":"IDLE","sdcard":true});
        print.as_object_mut().unwrap().extend(report.as_object().unwrap().clone());
        let mut status = MachineStatus::default();
        status.lan_mode = true;
        status.apply(&json!({"print":print}).to_string()).unwrap();
        let model = json!({"display_name":"Bambu Lab A1","print":{"support_print_without_sd":true}});
        Self {
            status,
            model,
            filaments: vec![filament("PLA", 0)],
            flow: None,
            blacklist: serde_json::from_value(json!({"blacklist":[
                {"action":"prohibition","type":"TPU","slot":"ams","description":"TPU is not supported by AMS."},
                {"action":"warning","type":"PVA","description":"Damp PVA is flexible.","wiki":"https://wiki"}]}))
            .unwrap(),
        }
    }
    fn run_for(&self, sliced_for: &str) -> Vec<Notice> {
        PrintCheck {
            status: &self.status,
            model: &self.model,
            printer: "N2S",
            sliced_for,
            sliced_model: &json!({"display_name":"Bambu Lab P1S"}),
            project_filaments: self.filaments.len(),
            filaments: &self.filaments,
            diameters: &vec![0.4; self.status.readiness.extruder_count as usize],
            dynamic: false,
            with_track_switch: false,
            flow_calibration: self.flow,
            timelapse: false,
            timelapse_internal: false,
            timelapse_warning: None,
            allow_abnormal_storage: false,
            allow_memory_print: false,
            blacklist: &self.blacklist,
            softens_at: &|id| (id == "GFA00").then_some(45),
        }
        .run()
    }
    fn texts(&self) -> Vec<String> {
        self.run_for("N2S").iter().map(|n| n.text(str::to_owned)).collect()
    }
    fn statuses(&self) -> Vec<PrintStatus> {
        self.run_for("N2S").iter().map(|n| n.status).collect()
    }
}

#[test]
fn an_error_ends_the_checks_in_the_original_order() {
    use PrintStatus::*;
    let idle = json!({"nozzle_diameter":"0.4","nozzle_type":"stainless_steel"});
    assert_eq!(Bench::new(idle).statuses(), []);
    for (report, expected) in [
        (json!({"sdcard":false}), vec![LanModeNoCard]),
        (json!({"home_flag":3 << 8}), vec![CardNotAvailable]),
        (json!({"home_flag":2 << 8}), vec![CardNotAvailable]),
        (json!({"gcode_state":"RUNNING","sdcard":false}), vec![InPrinting]),
        (json!({"gcode_state":"RUNNING","gcode_file":"auto_cali_for_user.gcode","stg_cur":1}), vec![InSystemPrinting]),
        (json!({"ams_status":0x0103}), vec![InPrinting]),
        (json!({"upgrade_state":{"force_upgrade":true},"gcode_state":"RUNNING"}), vec![NeedUpgrade]),
        (json!({"upgrade_state":{"dis_state":2}}), vec![InUpgrading]),
        (json!({"ams":{"ams":[],"cali_stat":3}}), vec![AmsSettingUp]),
        (json!({"cfg":"0","fun":"0","aux":"1000","stat":"0","device":{"type":2}}), vec![ModeNotFdm]),
    ] {
        assert_eq!(Bench::new(report.clone()).statuses(), expected, "{report}");
    }
    let mut bench = Bench::new(json!({"sdcard":false}));
    bench.model["print"]["support_print_without_sd"] = false.into();
    assert_eq!(bench.statuses(), [NoCard]);
    bench = Bench::new(json!({}));
    bench.filaments[0].source = None;
    assert!(bench.texts()[0].starts_with(READY));
}

#[test]
fn models_must_fit_the_plate() {
    let mut bench = Bench::new(json!({}));
    let texts = |b: &Bench, m| b.run_for(m).iter().map(|n| n.text(str::to_owned)).collect::<Vec<_>>();
    assert!(
        texts(&bench, "C12")[0]
            .starts_with("The selected printer (A1) is incompatible with the print file configuration (P1S).")
    );
    assert!(texts(&bench, "")[0].starts_with("The selected printer (A1) has an unknown model"));
    bench.model["compatible_machine"] = json!(["C12"]);
    assert!(texts(&bench, "C12").is_empty());
}

#[test]
fn nozzles_are_compared_with_the_slice() {
    use PrintStatus::*;
    let mut bench = Bench::new(json!({"nozzle_diameter":"0.6","nozzle_type":"stainless_steel"}));
    let text = "The current nozzle diameter (0.6mm) doesn't match with the slicing file (0.4mm).";
    assert!(bench.texts()[0].starts_with(text));
    assert!(!NozzleDiameterMismatch.blocks() && !NozzleDiameterMismatch.about_filament());
    bench.filaments[0].hardness = 40;
    assert_eq!(bench.statuses(), [NozzleDiameterMismatch, NozzleTypeMismatch]);
    let hard = "The hardness of current material (PLA) exceeds the hardness of nozzle(Stainless Steel).";
    assert!(bench.texts()[1].starts_with(hard));
    // The E3D nozzle on a P1 is known from a flag.
    let e3d = Bench::new(json!({"nozzle_diameter":"0.4","nozzle_type":"hardened_steel","flag3":1 << 10}));
    assert!(
        e3d.texts()[0]
            .starts_with("The nozzle flow setting of nozzle(High Flow) doesn't match with the slicing file(Standard).")
    );
    let mut two = Bench::new(json!({"cfg":"0","fun":"0","aux":"1000","stat":"0","device":{
        "extruder":{"state":2,"info":[{"id":0,"hnow":0},{"id":1,"hnow":1}]},
        "nozzle":{"info":[{"id":0,"diameter":0.4,"type":"HS01"},{"id":1,"diameter":0.6,"type":"HS01"}]}}}));
    two.filaments[0].nozzles = vec![nozzle(1, "0.4", NozzleFlow::Standard)];
    assert!(two.texts()[0].starts_with("The left nozzle diameter(0.6mm) of current printer doesn't match"));
}

#[test]
fn the_rack_needs_a_matching_nozzle_and_a_free_place() {
    let rack = |count: i32, kind: &str| {
        let own = (0..count).map(|i| json!({"id":16 + i,"diameter":0.4,"type":kind}));
        let list: Vec<_> = [json!({"id":0,"diameter":0.4,"type":"HS01"})].into_iter().chain(own).collect();
        json!({"cfg":"0","fun":format!("{:x}", 1u64 << 60),"aux":"1000","stat":"0",
            "device":{"nozzle":{"info":list},"holder":{"stat":0,"pos":0,"info":1}}})
    };
    let mut bench = Bench::new(rack(6, "HH01"));
    assert_eq!(bench.statuses(), [PrintStatus::RackFull]);
    bench.filaments[0].nozzles = vec![nozzle(0, "0.6", NozzleFlow::HighFlow)];
    let text = "The printer has no nozzle matching the slicing file (High Flow 0.6mm). Please install a matching";
    assert!(bench.texts()[0].starts_with(text), "{:?}", bench.texts());
    bench = Bench::new(rack(2, "HH01"));
    let flow = nozzle(0, "0.4", NozzleFlow::HighFlow);
    let groups = (0..3).map(|group| LogicalNozzle { group, ..flow.clone() }).collect();
    bench.filaments[0].nozzles = groups;
    let text = "There are not enough available hotends currently. Please re-slice to avoid filament waste.";
    assert_eq!(bench.texts(), [text]);
}

#[test]
fn filaments_and_choices_give_advice() {
    use PrintStatus::*;
    let mut bench = Bench::new(json!({"nozzle_diameter":"0.4","nozzle_type":"stainless_steel","hw_switch_state":1,
        "ams":{"tray_now":"254"},"vt_tray":{"id":"254","tray_info_idx":"GFA00"}}));
    bench.filaments = vec![filament("PVA", 0), filament("TPU", 255)];
    bench.filaments[1].chamber = 40;
    bench.filaments[1].source.as_mut().unwrap().material = "PETG".into();
    assert_eq!(bench.statuses(), [MixedMapping]);
    bench.model["print"]["support_ams_ext_mix_print"] = true.into();
    assert_eq!(bench.statuses(), [FilamentCaution, MixedSources, ExternalMismatch, HotChamber, Softening]);
    let texts = bench.texts();
    assert_eq!(texts[3], "[ TPU ] requires printing in a high-temperature environment.");
    assert_eq!(texts[4], "The filament on extruder may soften. Please unload.");
    bench.filaments[1].source = Some(Source { ams: 1, ..Source::default() });
    let last = bench.run_for("N2S").pop().unwrap();
    assert_eq!((last.status, last.text(str::to_owned).as_str()), (FilamentForbidden, "TPU is not supported by AMS."));

    let mut soft = Bench::new(json!({}));
    soft.model["auto_cali_not_support_filaments"] = json!(["GFA00"]);
    soft.flow = Some(Choice::Auto);
    assert_eq!(soft.statuses(), [TpuAutoCalibration]);
    soft.flow = Some(Choice::On);
    assert_eq!(soft.statuses(), [TpuCalibrationOn]);
}

#[test]
fn flow_calibration_comes_from_the_best_known_source() {
    let of = |report| Bench::new(report).status.readiness;
    assert!(of(json!({"support_flow_calibration":true})).calibrates_flow("series_n"));
    // Old firmware of the A1 does not set the home flag.
    assert!(of(json!({"support_flow_calibration":true,"home_flag":256})).calibrates_flow("series_n"));
    assert!(!of(json!({"support_flow_calibration":true,"home_flag":256})).calibrates_flow("series_o"));
    assert!(!of(json!({"home_flag":65536})).calibrates_flow("series_p1p"));
}
