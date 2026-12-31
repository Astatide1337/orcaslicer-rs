//! `Field::get_value_by_opt_type`: what a text typed into a field becomes, with the message about it.
use crate::{App, fields::Change, widgets::Edit};
use eframe::egui::Context;
use orca_config::{
    ConfigOption, DynamicConfig, Value,
    bed::is_valid_bed_exclude_volumes_string,
    cxx::{ostream_f64, stream_f64, stream_i32},
    defs::OptionDef,
    enums::{BedExcludeVolumeMode, ConfigEnum, GCodeThumbnailsFormat},
    thumbnails::{ThumbnailErrors, parse_list},
};
use orca_i18n::Language;
use orca_regex::Regex;

const VOLUMES: &str = "Invalid collision volume format. Use XxY, XxY, ... or ZMIN..ZMAX;XxY, XxY, ... and separate multiple volumes with |.";
const COPY_VOLUMES: &str = "This definition contains collision-volume syntax. Add it to the toolhead collision volumes for G-code checking and travel avoidance? The existing excluded bed area will be preserved.";
const PATTERN: &str = "Invalid pattern. Use N, N#K, or a comma-separated list with optional #K per entry. Examples: 5, 5#2, 1,7,9, 5,9#2,18.";
const THUMBNAILS: &str = "Invalid input format. Expected vector of dimensions in the following format: \"%1%\"";
/// The parts of a rotation template. That of the sparse infill also knows repeats.
const ROTATIONS: &str = r##"[#][\d]+[!]?|[+\-]?[\d.]+[%]?[*]?[\d]*[/NnZz$LlUuQq~^|#]?[+\-]?[\d.]*[%#'"cm]?[m]?"##;

/// A message with one button.
#[derive(Debug, PartialEq)]
pub struct Message {
    pub title: String,
    pub text: String,
    /// The icon at the left. An error has the grey logo.
    pub logo: &'static str,
}
#[derive(Debug, PartialEq)]
pub struct Question {
    pub title: String,
    pub text: String,
    pub logo: &'static str,
    pub answers: [String; 2],
}
/// The text to take over, unless the setting keeps its value.
#[derive(Debug, Default, PartialEq)]
pub struct Typed {
    pub text: Option<String>,
    pub errors: Vec<Message>,
}

/// `double_to_string`
pub fn shown(v: f64) -> String {
    let text = format!("{v:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}
/// `wxString::ToDouble`: a number followed by something else is not valid, but known.
fn number(text: &str) -> (f64, bool) {
    let text = text.trim_start();
    text.parse().map_or_else(|_| (stream_f64(text).value, false), |v| (v, true))
}
pub fn error(cat: &Language, text: String) -> Message {
    Message { title: cat.tr("%s error").replace("%s", "Orca Slicer"), text, logo: "" }
}

/// `old`: the text of the present value. `answer`: what a user said to the question returned before.
pub fn check(
    (def, id): (&OptionDef, &str),
    option: &ConfigOption,
    typed: &str,
    old: &str,
    cat: &Language,
    answer: Option<bool>,
) -> Result<Typed, Question> {
    let mut errors = vec![];
    let mut fail = |text: &str| errors.push(error(cat, cat.tr(text).into()));
    let (min, max) = (f64::from(def.min), f64::from(def.max));
    let text = match &option.value {
        _ if typed.is_empty() && !matches!(option.value, Value::String(_) | Value::Strings(_) | Value::Points(_)) => {
            None
        }
        Value::Int(_) | Value::Ints(_) if def.enum_values.is_empty() => {
            // `SpinCtrl` takes only digits and keeps to its limits by itself.
            typed.trim().parse::<i32>().ok().map(|v| f64::from(v).clamp(min, max).to_string())
        }
        Value::Int(_) | Value::Ints(_) => {
            let v = typed.trim_start().parse::<i32>().unwrap_or_else(|_| {
                fail("Invalid numeric.");
                stream_i32(typed).value
            });
            let mut v = f64::from(v);
            if !def.is_value_valid(v) {
                fail("Value is out of range.");
                v = v.clamp(min, max);
            }
            Some(v.to_string())
        }
        Value::Float(_) | Value::Floats(_) | Value::Percent(_) | Value::Percents(_) => {
            let single = matches!(option.value, Value::Percent(_));
            let typed = if single { typed.strip_suffix('%').unwrap_or(typed) } else { typed };
            if typed.ends_with('%') {
                let label = cat.tr(if def.full_label.is_empty() { def.label } else { def.full_label });
                errors.push(error(cat, cat.tr("%s can’t be a percentage").replace("%s", label)));
                return Ok(Typed { text: Some(min.to_string()), errors });
            }
            let typed = typed.replacen(',', ".", 1);
            let (mut v, valid) = if typed == "." { (0., true) } else { number(&typed) };
            if !valid {
                fail("Invalid numeric.");
            }
            if !def.is_value_valid(v) {
                if id.starts_with("retraction_distances_when_cut") {
                    let text = cat.tr("Value %s is out of range. The valid range is from %d to %d.").to_owned();
                    let text = text.replacen("%s", &typed, 1).replacen("%d", &min.to_string(), 1);
                    let title = format!("{}: {id}", cat.tr("Parameter validation"));
                    errors.push(Message { title, text: text.replacen("%d", &max.to_string(), 1), logo: "OrcaSlicer" });
                    return Ok(Typed { text: None, errors });
                }
                fail("Value is out of range.");
                v = v.clamp(min, max);
            }
            Some(v.to_string())
        }
        Value::FloatOrPercent(_) | Value::FloatsOrPercents(_) => {
            let compact = typed.replacen(',', ".", 1).replace(' ', "");
            let (body, unit) = compact.strip_suffix("mm").map_or((compact.as_str(), false), |body| (body, true));
            let (body, mut percent) = body.strip_suffix('%').map_or((body, false), |body| (body, true));
            let (mut v, valid) = number(body);
            let mut digits = body.to_owned();
            let length = def.sidetext.contains("mm ");
            if unit && percent || !valid || !v.is_finite() {
                fail("Invalid numeric.");
                v = 0_f64.clamp(min, max);
                (digits, percent) = (shown(v), false);
            } else {
                let speed = def.sidetext.contains("mm/s");
                let missing = !percent && !unit && (speed && v > max || length && v > def.max_literal);
                if !def.is_value_valid(v) {
                    fail("Value is out of range.");
                    v = v.clamp(min, max);
                    percent |= missing;
                    digits = shown(v);
                } else if missing && typed != old {
                    let unit = if speed { "mm/s" } else { "mm" };
                    percent = answer.ok_or_else(|| {
                        let text = cat.tr("Is it %s%% or %s %s?").replace("%%", "%");
                        Question {
                            title: format!("{}: {id}", cat.tr("Parameter validation")),
                            text: [digits.as_str(), &digits, unit].iter().fold(text, |t, v| t.replacen("%s", v, 1)),
                            logo: "OrcaSlicer",
                            answers: [format!("{digits}%"), format!("{digits} {}", cat.tr(unit))],
                        }
                    })?;
                }
            }
            if !percent && length && v > def.max_literal {
                if errors.is_empty() {
                    errors.push(error(cat, cat.tr("Value is out of range.").into()));
                }
                digits = shown(def.max_literal);
            }
            Some(if percent { digits + "%" } else { digits })
        }
        Value::String(_) if def.key == "thumbnails" => {
            let (list, found) = parse_list(typed, "PNG");
            if found.any() {
                errors.push(error(cat, thumbnail_errors(found, cat)));
            }
            let names = GCodeThumbnailsFormat::MAP;
            let names = |f| names.name(f as i32).unwrap_or_default();
            let size = |v: [f64; 2]| v.map(ostream_f64).join("x");
            let list: Vec<_> = list.into_iter().map(|(f, v)| format!("{}/{}", size(v), names(f))).collect();
            Some(list.join(", "))
        }
        Value::String(_) if def.key.ends_with("solid_infill_rotate_template") || is_sparse(def) => {
            let plain = |b: u8| b.is_ascii_digit() || b == b',' || b.is_ascii_whitespace() || b == 0x0b;
            Some(if typed.bytes().all(plain) { typed.into() } else { rotations(typed, is_sparse(def)) })
        }
        Value::String(_) | Value::Strings(_) if def.key.ends_with("bed_exclude_volumes") => {
            let valid = is_valid_bed_exclude_volumes_string(typed, f64::MAX);
            if !valid {
                fail(VOLUMES);
            }
            valid.then(|| typed.into())
        }
        Value::String(_) if def.key == "extra_solid_infills" => {
            let valid = typed.is_empty() || is_layers(typed);
            if !valid {
                fail(PATTERN);
            }
            valid.then(|| typed.into())
        }
        Value::Points(_) => {
            let typed = typed.replace(' ', "");
            let point = |p: &str| p.split_once('x').is_some_and(|(x, y)| number(x).1 && number(y).1);
            let list = typed.strip_suffix(',').unwrap_or(&typed);
            let valid = list.is_empty() || list.split(',').all(point);
            if !valid {
                let text = cat.tr("Invalid format. Expected vector format: \"%1%\"");
                errors.push(error(cat, text.replace("%1%", "XxY, XxY, ...")));
            }
            valid.then(|| list.into())
        }
        _ => Some(typed.into()),
    };
    Ok(Typed { text, errors })
}
fn is_sparse(def: &OptionDef) -> bool {
    def.key == "sparse_infill_rotate_template"
}
fn thumbnail_errors(found: ThumbnailErrors, cat: &Language) -> String {
    [
        (found.invalid_value, cat.tr(THUMBNAILS).replace("%1%", "XxY/EXT, XxY/EXT, ...")),
        (found.out_of_range, cat.tr("Input value is out of range").into()),
        (found.invalid_extension, cat.tr("Some extension in the input is invalid").into()),
    ]
    .into_iter()
    .filter_map(|(on, text)| on.then_some(text))
    .collect::<Vec<_>>()
    .join("\n\n")
}
/// Whatever is not part of a template is left out.
fn rotations(typed: &str, sparse: bool) -> String {
    let pattern = if sparse { format!("[BT][!]?|{ROTATIONS}[BT]?[!*]?") } else { ROTATIONS.to_owned() + "[!*]?" };
    let regex = Regex::new(pattern.as_bytes()).expect("a valid pattern");
    let found = regex.iter(typed.as_bytes()).filter_map(Result::ok);
    let found = found.filter_map(|m| m.get(0).and_then(|r| typed.get(r.clone())).map(str::to_owned));
    found.collect::<Vec<_>>().join(", ")
}
/// `N`, `N#K` or a list of them, which may be quoted.
fn is_layers(typed: &str) -> bool {
    const PATTERN: &str = r#"^\s*['"]?\s*\d+(?:\s*#\s*\d*)?(?:\s*,\s*\d+(?:\s*#\s*\d*)?)*\s*['"]?\s*$"#;
    Regex::new(PATTERN.as_bytes()).expect("a valid pattern").is_match(typed.as_bytes()).unwrap_or(false)
}

/// An edit that waits for an answer.
pub struct Pending {
    change: Change,
    text: String,
    question: Question,
}
impl App {
    /// Takes a typed text over, after a question where the original has one.
    pub fn apply_typed(&mut self, mut change: Change, typed: String, answer: Option<bool>) {
        let Some(def) = orca_config::defs::PRINT_CONFIG.get(change.key) else { return };
        let volumes =
            change.key == "bed_exclude_area" && (typed.contains('|') || typed.contains("..") && typed.contains(';'));
        if volumes {
            return self.copy_volumes(change, typed, answer);
        }
        let old = crate::fields::text(&change.value, change.index).unwrap_or_default();
        let id = if change.value.is_vector() && !matches!(change.value.value, Value::Points(_)) {
            format!("{}#{}", change.key, change.index)
        } else {
            change.key.to_owned()
        };
        match check((def, &id), &change.value, &typed, &old, &self.cat, answer) {
            Err(question) => self.settings.typed = Some(Pending { change, text: typed, question }),
            Ok(Typed { text, errors }) => {
                self.settings.errors.extend(errors);
                let Some(text) = text else { return };
                match crate::fields::parse(&change.value, change.index, &text) {
                    Ok(value) => {
                        change.value = value;
                        self.finish_edit(change, &text);
                    }
                    Err(e) => self.message = e,
                }
            }
        }
    }
    /// The bed area cannot hold volumes. They can be added to the setting that does.
    fn copy_volumes(&mut self, mut change: Change, typed: String, answer: Option<bool>) {
        let config = &self.editor.scene.config;
        if !is_valid_bed_exclude_volumes_string(&typed, config.float("printable_height").unwrap_or_default()) {
            let text = self.tr(VOLUMES);
            return self.settings.errors.push_back(error(&self.cat, text));
        }
        match answer {
            None => {
                let question = Question {
                    title: self.tr("Add collision volumes"),
                    text: self.tr(COPY_VOLUMES),
                    logo: "question",
                    answers: [self.tr("Yes"), self.tr("No")],
                };
                self.settings.typed = Some(Pending { change, text: typed, question });
            }
            Some(true) => {
                let mut config: DynamicConfig = config.clone();
                config.append_bed_exclude_volumes(&typed);
                let each = config.enumeration("bed_exclude_volume_mode") == Some(BedExcludeVolumeMode::PerExtruder);
                change.key = if each { "extruder_bed_exclude_volumes" } else { "bed_exclude_volumes" };
                change.index = 0;
                if let Some(value) = config.get(change.key) {
                    change.value = value.clone();
                    self.apply_field(change, Edit::Reset(value.clone()));
                }
            }
            Some(false) => {}
        }
    }
    pub fn typed_dialogs(&mut self, ctx: &Context) {
        use crate::release_dialogs::message_box;
        if let Some(message) = self.settings.errors.pop_front() {
            let logo = if message.logo.is_empty() {
                let path = self.root.join("images/OrcaSlicer_192px_grayscale.png");
                self.thumbnail(ctx, &path).map(|t| eframe::egui::Image::new(&t))
            } else {
                self.icon(message.logo)
            };
            let ok = self.tr("OK");
            if message_box(ctx, "setting error", (&message.title, &message.text), logo, &[&ok]).is_none() {
                self.settings.errors.push_front(message);
            }
            return;
        }
        let Some(pending) = self.settings.typed.take() else { return };
        let q = &pending.question;
        let (logo, answers) = (self.icon(q.logo), q.answers.each_ref().map(String::as_str));
        match message_box(ctx, "setting question", (&q.title, &q.text), logo, &answers) {
            Some(answer) => self.apply_typed(pending.change, pending.text, Some(answer == 0)),
            None => self.settings.typed = Some(pending),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::defs::PRINT_CONFIG;

    /// The accepted text or `None`, and the messages.
    fn run(key: &str, typed: &str, answer: Option<bool>) -> Result<(Option<String>, Vec<String>), String> {
        let def = PRINT_CONFIG.get(key).unwrap();
        let option = def.default_option();
        let old = crate::fields::text(&option, 0).unwrap();
        check((def, key), &option, typed, &old, &crate::App::new(std::path::Path::new(".")).cat, answer)
            .map(|t| (t.text, t.errors.into_iter().map(|e| e.text).collect()))
            .map_err(|q| q.text)
    }
    fn ok(key: &str, typed: &str) -> (String, String) {
        let (text, errors) = run(key, typed, None).unwrap();
        (text.unwrap_or("(kept)".into()), errors.join("|"))
    }
    #[test]
    fn numbers_stay_in_their_range() {
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(ok("layer_height", "0,24"), pair("0.24", ""));
        assert_eq!(ok("layer_height", ""), pair("(kept)", ""));
        assert_eq!(ok("layer_height", "0.2x"), pair("0.2", "Invalid numeric."));
        assert_eq!(ok("layer_height", "-1"), pair("0", "Value is out of range."));
        assert_eq!(ok("wall_loops", "9999"), pair("1000", ""));
        assert_eq!(ok("filament_flow_ratio", "50%"), pair("0", "Flow ratio can’t be a percentage"));
        let limits = PRINT_CONFIG.get("retraction_distances_when_cut").unwrap();
        let text = format!("Value 900 is out of range. The valid range is from {} to {}.", limits.min, limits.max);
        assert_eq!(ok("retraction_distances_when_cut", "900"), pair("(kept)", &text));
    }
    #[test]
    fn a_missing_percent_sign_is_asked_for() {
        assert_eq!(run("line_width", "50", None), Err("Is it 50% or 50 mm?".into()));
        assert_eq!(run("line_width", "50", Some(true)), Ok((Some("50%".into()), vec![])));
        let def = PRINT_CONFIG.get("line_width").unwrap();
        let limit = Some(shown(def.max_literal));
        assert_eq!(run("line_width", "50", Some(false)), Ok((limit.clone(), vec!["Value is out of range.".into()])));
        assert_eq!(run("line_width", "50 mm", None), Ok((limit, vec!["Value is out of range.".into()])));
        assert_eq!(run("line_width", "0.5 mm", None), Ok((Some("0.5".into()), vec![])));
        // Too much without a unit was meant as a percentage.
        let (text, errors) = ok("line_width", "2000");
        assert_eq!((text, errors.as_str()), (format!("{}%", shown(def.max.into())), "Value is out of range."));
    }
    #[test]
    fn lists_and_patterns_are_checked() {
        assert_eq!(ok("thumbnails", "48x48,300x300/jpg").0, "48x48/PNG, 300x300/JPG");
        let (text, errors) = ok("thumbnails", "48x48/abc, 2000x5, 7");
        assert_eq!((text.as_str(), errors.matches("\n\n").count()), ("48x48/PNG", 2));
        assert_eq!(ok("sparse_infill_rotate_template", "0, 90").0, "0, 90");
        assert_eq!(ok("sparse_infill_rotate_template", "45 ? +30%*2 B!").0, "45, +30%*2, B!");
        for (typed, valid) in [("5", true), ("5#2", true), ("1,7,9", true), ("'5, 9#2, 18'", true), ("a", false)] {
            assert_eq!(run("extra_solid_infills", typed, None).unwrap().1.is_empty(), valid, "{typed}");
        }
        assert_eq!(ok("bed_exclude_area", "0x0, 10x0, 10x10"), ("0x0,10x0,10x10".into(), String::new()));
        assert_eq!(ok("bed_exclude_area", "0x0, 10").0, "(kept)");
        assert_eq!(ok("bed_exclude_volumes", "0..5;0x0, 10x0, 10x10").1, "");
        assert_eq!(ok("bed_exclude_volumes", "nothing").1, VOLUMES);
    }
}
