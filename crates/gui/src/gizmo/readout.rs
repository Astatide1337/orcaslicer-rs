//! GLGizmoMeasure presentation uses a rounded conversion factor, including
//! for XYZ. The clipboard contains the same string that is on screen.
use super::*;
const EPSILON: f64 = 1e-4;
#[derive(Clone, Copy, Default)]
pub(super) struct Units(pub bool);
impl Units {
    fn convert(self, v: f64) -> f64 {
        if self.0 { v * 0.0393700787 } else { v }
    }
    fn length(self, v: f64) -> String {
        format!("{:.3} {}", self.convert(v), if self.0 { "in" } else { "mm" })
    }
    fn xyz(self, p: [f64; 3]) -> String {
        let [x, y, z] = p.map(|v| self.convert(v));
        format!("X: {x:.3}, Y: {y:.3}, Z: {z:.3}")
    }
    fn feature(self, p: &Picked) -> String {
        match p {
            Picked::Plane { .. } => "Plane".into(),
            Picked::Point(_) => "Point".into(),
            Picked::Edge([a, b], _) => format!("Edge (Length: {})", self.length(DVec3::from(*a).distance((*b).into()))),
            Picked::Circle { radius, .. } => format!("Circle (Diameter: {})", self.length(2. * radius)),
        }
    }
    fn rows(self, result: &measure::Measurement) -> Vec<(&'static str, String)> {
        let mut out = vec![];
        if let Some(a) = result.angle {
            out.push(("Angle", format!("{:.3}°", a.radians.to_degrees())))
        }
        let strict = result.strict.filter(|d| result.infinite.is_none_or(|i| (i.length - d.length).abs() > EPSILON));
        if let Some(d) = result.infinite {
            out.push((if strict.is_some() { "Perpendicular distance" } else { "Distance" }, self.length(d.length)));
        }
        if let Some(d) = strict {
            out.push(("Direct distance", self.length(d.length)))
        }
        if let Some(p) = result.xyz
            && DVec3::from(p).length() > EPSILON
        {
            out.push(("Distance XYZ", self.xyz(p)));
        }
        out
    }
}
impl Gizmo {
    pub(super) fn selection_rows(&mut self, ui: &mut Ui, assembly: bool) {
        let mut reset = None;
        const COLOURS: [Color32; 2] = [Color32::from_rgb(64, 196, 196), Color32::from_rgb(196, 64, 196)];
        let names = if assembly { ["Face 1 (Fixed)", "Face 2 (Moving)"] } else { ["Selection 1", "Selection 2"] };
        for (i, (name, colour)) in names.into_iter().zip(COLOURS).enumerate() {
            ui.horizontal(|ui| {
                ui.colored_label(colour, name);
                let feature = self.picks.get(i).map_or_else(|| "None".into(), |p| self.units.feature(&p.feature));
                ui.colored_label(colour, feature);
                if i < self.picks.len() && ui.button("Reset").clicked() {
                    reset = Some(i);
                }
            });
        }
        if let Some(i) = reset {
            self.picks.remove(i);
        }
        if !assembly {
            crate::panel::separator(ui);
            ui.label("Measure");
        }
    }
    pub(super) fn results(&self, ui: &mut Ui, result: &measure::Measurement) {
        for (label, value) in self.units.rows(result) {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.label(&value);
                if ui.button("Copy").tip("Copy to clipboard").clicked() {
                    ui.ctx().copy_text(format!("{label}: {value}"));
                }
            });
        }
    }
}
#[test]
fn measure_rows_replay() {
    let path =
        std::env::var_os("ORCA_MEASURE_ROWS").unwrap_or_else(|| "../../oracle/edit/measure_rows_expected.txt".into());
    let cases = std::fs::read_to_string(path).unwrap();
    assert!(!cases.is_empty());
    for row in cases.lines() {
        let (input, expected) = row.split_once('\t').unwrap();
        let mut it = input.split_whitespace();
        let units = Units(it.next().unwrap() == "1");
        let p = std::array::from_fn(|_| it.next().unwrap().parse().unwrap());
        let m = measure::measure(measure::Feature::Point([0.; 3]), measure::Feature::Point(p), false).unwrap();
        let rows = units.rows(&m);
        assert_eq!(format!("{}|{}", rows[0].1, rows[1].1), expected, "{row}");
    }
}
#[test]
fn direct_and_perpendicular_are_distinct() {
    let mut result =
        measure::measure(measure::Feature::Point([2., 1., 0.]), measure::Feature::Edge([[0.; 3], [1., 0., 0.]]), false)
            .unwrap();
    let labels = |m: &measure::Measurement| Units(false).rows(m).into_iter().map(|r| r.0).collect::<Vec<_>>();
    assert_eq!(labels(&result)[..2], ["Perpendicular distance", "Direct distance"]);
    result.strict = result.infinite;
    result.xyz = Some([0.; 3]);
    assert_eq!(labels(&result), ["Distance"]);
}
