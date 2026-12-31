//! The filament print sequence of a plate: `PlateSettingsDialog`, `OtherLayersSeqPanel` and `DragCanvas`.
use super::*;
use orca_config::{DynamicConfig, Value};

/// `MIN_LAYER_VALUE` and `MAX_LAYER_VALUE`; the last one stands for "End".
const MIN_LAYER: i32 = 2;
const MAX_LAYER: i32 = i32::MAX - 1;

#[derive(Clone, PartialEq, Debug)]
struct Range {
    begin: Option<i32>,
    end: Option<i32>,
    order: Vec<i32>,
}
impl Range {
    /// `LayerSeqInfo::operator<`: ranges without a first layer go last.
    fn key(&self) -> (i32, i32) {
        let number = |v: Option<i32>| v.filter(|&v| v >= MIN_LAYER).unwrap_or(i32::MAX);
        (number(self.begin), number(self.end))
    }
}

pub(super) struct Orders {
    count: i32,
    /// `None` is "Auto".
    first: Option<Vec<i32>>,
    other: bool,
    ranges: Vec<Range>,
    text: Option<(Id, String)>,
}

impl Orders {
    pub fn new(plate: &DynamicConfig, count: usize) -> Self {
        let count = count.max(1) as i32;
        let first = plate.ints("first_layer_print_sequence").filter(|v| !v.is_empty()).map(<[i32]>::to_vec);
        let ranges: Vec<Range> = orca_plates::other_layers_print_sequence(plate)
            .iter()
            .map(|r| Range { begin: Some(r[0].max(MIN_LAYER)), end: Some(r[1].min(MAX_LAYER)), order: r[2..].to_vec() })
            .collect();
        let other = !ranges.is_empty();
        let mut orders = Self { count, first, other, ranges, text: None };
        if !other {
            orders.append();
        }
        orders
    }
    fn all(&self) -> Vec<i32> {
        (1..=self.count).collect()
    }
    /// `append_layer`: the first range covers every layer after the first.
    fn append(&mut self) {
        let begin = self.ranges.is_empty().then_some(MIN_LAYER);
        let order = self.all();
        self.ranges.push(Range { begin, end: Some(MAX_LAYER), order });
    }
    /// A number typed into the first or last layer of a range.
    fn commit(&mut self, index: usize, last: bool, text: &str) {
        let range = &mut self.ranges[index];
        if text.is_empty() {
            *if last { &mut range.end } else { &mut range.begin } = None;
        } else {
            // atoi: the leading digits, or nothing.
            let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
            let value = digits.parse::<i64>().unwrap_or(0).clamp(MIN_LAYER.into(), MAX_LAYER.into()) as i32;
            if !last {
                if range.end.is_some_and(|end| end < value) {
                    range.end = Some(value);
                }
                range.begin = Some(value);
            } else if range.begin.is_none_or(|begin| begin <= value) {
                range.end = Some(value);
            } else if range.end.is_none() {
                range.end = range.begin;
            }
        }
        self.ranges.sort_by_key(Range::key);
    }
    /// Writes the choices into the settings of the plate, or says why it cannot.
    pub fn store(&self, plate: &mut DynamicConfig) -> Result<(), &'static str> {
        if self.other && self.ranges.iter().any(|r| r.begin.is_none() || r.end.is_none()) {
            return Err("Please input layer value (>= 2).");
        }
        match &self.first {
            Some(order) if order != &[0] => plate.insert("first_layer_print_sequence", Value::Ints(order.clone())),
            _ => {
                plate.remove("first_layer_print_sequence");
            }
        }
        if self.other && !self.ranges.is_empty() {
            let values = self.ranges.iter().flat_map(|r| {
                [r.begin.unwrap_or_default(), r.end.unwrap_or_default()].into_iter().chain(r.order.iter().copied())
            });
            plate.insert("other_layers_print_sequence", Value::Ints(values.collect()));
            plate.insert("other_layers_print_sequence_nums", Value::Int(self.ranges.len() as i32));
        } else {
            plate.remove("other_layers_print_sequence");
            plate.remove("other_layers_print_sequence_nums");
        }
        Ok(())
    }
    pub fn draw(&mut self, ui: &mut Ui, cat: &Language, colors: &[String], mixed: bool) {
        let auto_or_customize = |ui: &mut Ui, label: &str, custom: &mut bool| {
            ui.horizontal(|ui| {
                ui.add_sized([230., 20.], Label::new(cat.tr(label)));
                ui.add_enabled_ui(!mixed, |ui| {
                    let name = |custom| cat.tr(if custom { "Customize" } else { "Auto" });
                    ComboBox::from_id_salt(label).selected_text(name(*custom)).show_ui(ui, |ui| {
                        for value in [false, true] {
                            ui.selectable_value(custom, value, name(value));
                        }
                    });
                });
            });
        };
        let mut first = self.first.is_some();
        auto_or_customize(ui, "First layer filament sequence", &mut first);
        if first != self.first.is_some() {
            self.first = first.then(|| self.all());
        }
        if let Some(order) = &mut self.first {
            swatches(ui, Id::new("first layer order"), order, colors);
        }
        auto_or_customize(ui, "Other layer filament sequence", &mut self.other);
        if self.other {
            let mut typed = None;
            for (i, range) in self.ranges.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(cat.tr("Layer"));
                    for (last, value) in [(false, range.begin), (true, range.end)] {
                        if last {
                            ui.label(cat.tr("to"));
                        }
                        let id = Id::new(("layer range", i, last));
                        let end = value == Some(MAX_LAYER);
                        let mut text = match &self.text {
                            Some((editing, text)) if *editing == id => text.clone(),
                            _ if end => cat.context("Layer range", "End").to_owned(),
                            _ => value.map(|v| v.to_string()).unwrap_or_default(),
                        };
                        let response = ui.add_enabled(!end, TextEdit::singleline(&mut text).id(id).desired_width(60.));
                        if response.changed() {
                            self.text = Some((id, text.clone()));
                        }
                        if response.lost_focus() && self.text.as_ref().is_some_and(|t| t.0 == id) {
                            typed = self.text.take().map(|(_, text)| (i, last, text));
                        }
                        if last {
                            ComboBox::from_id_salt(("layer end", i)).selected_text("").width(20.).show_ui(ui, |ui| {
                                if ui.selectable_label(end, cat.context("Layer range", "End")).clicked() {
                                    range.end = Some(MAX_LAYER);
                                }
                                if ui.selectable_label(!end, cat.tr("Customize")).clicked() && end {
                                    range.end = None;
                                }
                            });
                        }
                    }
                });
                swatches(ui, Id::new(("layer order", i)), &mut range.order, colors);
            }
            if let Some((i, last, text)) = typed {
                self.commit(i, last, &text);
            }
            ui.horizontal(|ui| {
                if ui.button("+").clicked() {
                    self.append();
                }
                if ui.add_enabled(self.ranges.len() > 1, Button::new("−")).clicked() {
                    self.ranges.pop();
                }
            });
        }
        if mixed {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                cat.tr("The filament list contains mixed filaments. Custom filament sequence will not take effect."),
            );
        }
    }
}

/// `DragCanvas`: dropping a filament on another one exchanges their places.
fn swatches(ui: &mut Ui, id: Id, order: &mut [i32], colors: &[String]) {
    let mut swap = None;
    ui.horizontal_wrapped(|ui| {
        for (at, &filament) in order.iter().enumerate() {
            if at > 0 {
                ui.label("›");
            }
            let (rect, response) = ui.allocate_exact_size(vec2(28., 28.), Sense::click_and_drag());
            let color = usize::try_from(filament - 1).ok().and_then(|i| colors.get(i));
            let [r, g, b, _] = orca_config::flush::parse_color4(color.map_or("#26A69A", String::as_str));
            let fill = Color32::from_rgb(r, g, b);
            let dragged = response.dnd_hover_payload::<(Id, usize)>().is_some_and(|p| p.0 == id && p.1 != at);
            let edge = if dragged { ui.visuals().selection.stroke.color } else { Color32::GRAY };
            ui.painter().rect(rect, 4., fill, Stroke::new(if dragged { 3. } else { 1. }, edge), StrokeKind::Inside);
            let ink = if u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 128_000 {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, filament, FontId::proportional(14.), ink);
            response.dnd_set_drag_payload((id, at));
            if let Some(from) = response.dnd_release_payload::<(Id, usize)>()
                && from.0 == id
            {
                swap = Some((from.1, at));
            }
        }
    });
    if let Some((from, to)) = swap {
        order.swap(from, to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_the_orders_as_the_plate_of_the_original_does() {
        let mut plate = DynamicConfig::default();
        let mut orders = Orders::new(&plate, 3);
        orders.store(&mut plate).unwrap();
        assert!(plate.keys().next().is_none(), "Auto writes nothing");

        orders.first = Some(vec![3, 1, 2]);
        orders.other = true;
        orders.commit(0, false, "9");
        orders.append();
        assert_eq!(orders.store(&mut plate), Err("Please input layer value (>= 2)."));
        // A first layer below 2 becomes 2, and the ranges are sorted by their first layers.
        orders.commit(1, false, "1");
        assert_eq!(orders.ranges.iter().map(|r| r.begin).collect::<Vec<_>>(), [Some(2), Some(9)]);
        // A last layer before the first one is refused.
        orders.commit(1, true, "20");
        orders.commit(1, true, "4");
        orders.commit(0, true, "8");
        orders.ranges[0].order = vec![2, 1, 3];
        orders.store(&mut plate).unwrap();
        assert_eq!(plate.ints("first_layer_print_sequence"), Some(&[3, 1, 2][..]));
        assert_eq!(plate.ints("other_layers_print_sequence"), Some(&[2, 8, 2, 1, 3, 9, 20, 1, 2, 3][..]));
        assert_eq!(plate.int("other_layers_print_sequence_nums"), Some(2));

        let mut plates = orca_plates::PartPlateList::new([200.; 3], Default::default());
        plates.plates[0].config = plate;
        plates.plates[0].update_first_layer_print_sequence_when_delete_filament(0);
        assert_eq!(plates.plates[0].get_first_layer_print_sequence(), [2, 1]);
        plates.plates[0].update_first_layer_print_sequence(3);
        assert_eq!(plates.plates[0].get_other_layers_print_sequence(), [&[2, 8, 1, 2, 3], &[9, 20, 1, 2, 3]]);
    }
}
