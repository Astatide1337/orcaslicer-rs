//! Exit codes and `result.json`.

use orca_config::dynamic::Substitution;
use orca_config::nlohmann;
use serde_json::{Map, Value, json};
use std::path::Path;

/// The numbers and messages of `cli_errors`, which scripts rely on.
macro_rules! codes {
    ($($name:ident = $code:literal, $message:literal;)*) => {
        $(pub const $name: i32 = $code;)*
        pub fn message(code: i32) -> &'static str {
            match code { $($code => $message,)* _ => "" }
        }
    };
}
codes! {
    SUCCESS = 0, "Success.";
    INVALID_PARAMS = -2, "Invalid parameters to the slicer.";
    FILE_NOT_FOUND = -3, "The input files to the slicer are not found.";
    FILELIST_INVALID_ORDER = -4, "File list order to the slicer is invalid. Please make sure the 3mf in the first place.";
    CONFIG_FILE_ERROR = -5, "The input preset file is invalid and can not be parsed.";
    DATA_FILE_ERROR = -6, "The input model file to the slicer can not be parsed.";
    INVALID_PRINTER_TECH = -7, "Unsupported printer technology (not FDM).";
    UNSUPPORTED_OPERATION = -8, "Unsupported CLI instruction.";
    SCALE_TO_FIT_ERROR = -10, "Failed scaling an object to fit the plate.";
    NEW_MACHINE_NOT_SUPPORTED = -16, "The selected printer is not compatible with the 3mf.";
    PROCESS_NOT_COMPATIBLE = -17, "The selected printer is not compatible with the process preset in the 3mf.";
    INVALID_VALUES = -18, "Invalid parameter value(s) included in the 3mf file.";
    POSTPROCESS_NOT_SUPPORTED = -19, "post_process is not supported under CLI.";
    MODIFIED_PARAMS_TO_PRINTER = -23, "Found modified parameter in printer preset in the 3mf file, which should not be changed.";
    FILE_VERSION_NOT_SUPPORTED = -24, "Unsupported 3MF version. Please make sure the 3MF file was created with the official version of Bambu Studio, not a beta version.";
    EXPORT_STL_ERROR = -11, "Failed exporting STL files.";
    EXPORT_3MF_ERROR = -13, "Failed exporting 3mf files.";
    EXPORT_STATISTICS_ERROR = -25, "Failed exporting the G-code statistics.";
    NO_SUITABLE_OBJECTS = -50, "The plate has nothing to slice: it is empty, or no object on it is both printable and fully inside the print volume.";
    VALIDATE_ERROR = -51, "There are some incorrect slicing parameters in the 3mf. Please verify the slicing of all plates in Orca Slicer before uploading.";
    OBJECTS_PARTLY_INSIDE = -52, "Some objects are located over the boundary of the heated bed.";
    EXPORT_CACHE_DIRECTORY_CREATE_FAILED = -53, "Failed creating directory when exporting cache data.";
    EXPORT_CACHE_WRITE_FAILED = -54, "Failed exporting cache data.";
    SLICING_TIME_EXCEEDS_LIMIT = -58, "Slicing time of a certain plate exceeds the limit. Please simplify the model or use a larger slicing layer height.";
    TRIANGLE_COUNT_EXCEEDS_LIMIT = -59, "Triangle count of single plate exceeds the limit. Please simplify the model and try to upload again.";
    NO_SUITABLE_OBJECTS_AFTER_SKIP = -60, "No printable objects to slice after skipping.";
    FILAMENT_NOT_MATCH_BED_TYPE = -61, "Filaments are not compatible with the plate type. Please verify the slicing of all plates in Orca Slicer before uploading.";
    FILAMENTS_DIFFERENT_TEMP = -62, "The temperature difference of the filaments used is too large. Please verify the slicing of all plates in Orca Slicer before uploading.";
    OBJECT_COLLISION_IN_SEQ_PRINT = -63, "Object conflicts were detected when using print-by-object mode. Please verify the slicing of all plates in Orca Slicer before uploading.";
    OBJECT_COLLISION_IN_LAYER_PRINT = -64, "Object conflicts were detected. Please verify the slicing of all plates in Orca Slicer before uploading.";
    FILAMENT_CAN_NOT_MAP = -66, "Some filaments cannot be mapped to correct extruders for multi-extruder Printer.";
    ONLY_ONE_TPU_SUPPORTED = -67, "Not support printing 2 or more TPU filaments.";
    FILAMENTS_NOT_SUPPORTED_BY_EXTRUDER = -68, "Some filaments cannot be printed on the extruder mapped to.";
    MIXED_FILAMENT_INVALID = -69, "A mixed filament is invalid: its components are different filament types, or it has no filament of its own.";
    SLICING_ERROR = -100, "Failed slicing the model. Please verify the slicing of all plates on Orca Slicer before uploading.";
    GCODE_PATH_CONFLICTS = -101, " G-code conflicts detected after slicing. Please make sure the 3mf file can be successfully sliced in the latest Orca Slicer. If the file slices normally in Orca Slicer, try moving the wipe tower further from other models, as we use more conservative parameters for it during upload.";
    GCODE_PATH_IN_UNPRINTABLE_AREA = -102, "Found G-code in unprintable area of multi-extruder printers after slicing. Please make sure the 3mf file can be successfully sliced in the latest Orca Slicer.";
}

/// Why the program stops early.
#[derive(Debug)]
pub struct Exit {
    pub code: i32,
    pub plate: i32,
    pub message: String,
}
impl From<i32> for Exit {
    fn from(code: i32) -> Self {
        Self { code, plate: 0, message: message(code).into() }
    }
}
pub type Result<T> = std::result::Result<T, Exit>;

/// A function of the original that this program does not have yet.
pub fn unported(what: &str) -> Exit {
    eprintln!("orca-slicer: {what} is not implemented yet");
    UNSUPPORTED_OPERATION.into()
}

#[derive(Debug, Default)]
pub struct SlicedPlate {
    pub id: usize,
    pub time: u64,
    pub time_with_cache: u64,
    pub triangles: usize,
    pub warning: String,
}

/// What `result.json` tells about a run.
#[derive(Debug, Default)]
pub struct Report {
    pub directory: String,
    pub plates: Vec<SlicedPlate>,
    pub prepare_time: u64,
    pub export_time: u64,
    pub layer_height: f32,
    pub sparse_infill_density: f32,
    pub wall_loops: i32,
    pub warnings: Vec<Value>,
    /// Other printers that can print the project.
    pub upward_machines: Vec<String>,
    pub strict: bool,
    /// How many copies of the plate's objects `--repetitions` added.
    pub copies: usize,
}
impl Report {
    pub fn warn(&mut self, class: &str, mut details: Value) {
        details["class"] = class.into();
        self.warnings.push(details);
    }

    /// Values of `file` that this version does not know.
    pub fn substitutions(&mut self, file: &str, list: &[Substitution]) {
        for s in list {
            let (key, old, new) = (s.def.key, &s.old_value, s.new_value.serialize().unwrap_or_default());
            eprintln!("warning: {file}: value \"{old}\" for {key} is not valid, using \"{new}\" instead");
            let details = json!({"file": file, "key": key, "old_value": old, "new_value": new});
            self.warn("config_value_substituted", details);
        }
    }

    fn json(&self, code: i32, plate: i32, message: &str) -> String {
        let mut root = Map::new();
        for (key, value) in [
            ("plate_index", json!(plate)),
            ("return_code", json!(code)),
            ("error_string", json!(message)),
            ("prepare_time", json!(self.prepare_time)),
            ("export_time", json!(self.export_time)),
            ("layer_height", json!(f64::from(self.layer_height))),
            ("wall_loops", json!(self.wall_loops)),
            ("sparse_infill_density", json!(f64::from(self.sparse_infill_density))),
            ("warnings", json!(self.warnings)),
            ("strict_mode", json!(self.strict)),
        ] {
            root.insert(key.into(), value);
        }
        if !self.upward_machines.is_empty() {
            root.insert("upward_compatible_machine".into(), json!(self.upward_machines));
        }
        if !self.plates.is_empty() {
            let plates = self.plates.iter().map(|p| {
                json!({"id": p.id, "sliced_time": p.time, "sliced_time_with_cache": p.time_with_cache,
                    "triangle_count": p.triangles, "warning_message": p.warning})
            });
            root.insert("sliced_plates".into(), plates.collect());
        }
        if self.copies > 0 && code == 0 {
            root.insert("sliced_count".into(), json!((self.copies + 1).to_string()));
        }
        nlohmann::to_string_pretty(&root, "\t") + "\n"
    }

    /// `record_exit_reson`. Upstream writes the file on Linux only and does not mind when it cannot. Our
    /// window reads it on every system.
    pub fn write(&self, code: i32, plate: i32, message: &str) {
        if cfg!(target_os = "linux") || std::env::var_os("ORCA_GUI_PROGRESS").is_some() {
            let _ = std::fs::write(Path::new(&self.directory).join("result.json"), self.json(code, plate, message));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_time_excludes_uncached_geometry() {
        let mut report = Report::default();
        report.plates.push(SlicedPlate { id: 1, time: 19, time_with_cache: 3, ..SlicedPlate::default() });
        let result: Value = serde_json::from_str(&report.json(0, 0, message(0))).unwrap();
        assert_eq!(result["sliced_plates"][0]["sliced_time"], 19);
        assert_eq!(result["sliced_plates"][0]["sliced_time_with_cache"], 3);
    }

    #[test]
    fn numbers_are_written_as_the_original_writes_them() {
        let mut report = Report { layer_height: 0.2, sparse_infill_density: 15., wall_loops: 2, ..Report::default() };
        report.plates.push(SlicedPlate { id: 1, triangles: 12, ..SlicedPlate::default() });
        let text = report.json(0, 0, message(0));
        assert!(text.starts_with("{\n\t\"error_string\": \"Success.\",\n\t\"export_time\": 0,\n"));
        assert!(text.contains("\t\"layer_height\": 0.20000000298023224,\n"));
        assert!(text.contains("\t\"sparse_infill_density\": 15.0,\n"));
        assert!(text.contains("\t\"sliced_plates\": [\n\t\t{\n\t\t\t\"id\": 1,\n"));
        assert!(text.ends_with("\t\"wall_loops\": 2,\n\t\"warnings\": []\n}\n"));
    }
}
