//! The layout of calib_dlg.cpp: framed groups, rows of a label and a field, and a footer.
use crate::controls::{Modal, Tip};
use crate::look::{Look, TEAL, TEXT};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Id, Layout, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2,
    vec2,
};

const FIELD: f32 = 120.;

/// The widest content of the groups, so that all of them are as wide.
fn width_key() -> Id {
    Id::new("calibration width")
}
fn width(ui: &Ui) -> f32 {
    ui.data(|d| d.get_temp(width_key())).unwrap_or(210.)
}

fn focus_key() -> Id {
    Id::new("calibration focus")
}
/// Gives the keyboard to the first field drawn from now on.
pub(super) fn focus_first(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(focus_key(), ()));
}

/// The dialog, as wide as its widest group. `true` is its cross or Escape.
pub(super) fn show(ctx: &egui::Context, title: &str, add: impl FnOnce(&mut Ui)) -> bool {
    let id = Id::new(("calibration", &title));
    Modal::new(id)
        .margin(10)
        .show(ctx, |ui| {
            crate::controls::title(ui, title);
            let known = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(210.);
            ui.data_mut(|d| d.insert_temp(width_key(), known));
            ui.set_width(known);
            ui.spacing_mut().item_spacing = vec2(4., 4.);
            add(ui);
            let seen = width(ui);
            if seen > known {
                ui.data_mut(|d| d.insert_temp(id, seen));
                ui.ctx().request_repaint();
            }
        })
        .should_close()
}

/// `LabeledStaticBox`
pub(super) fn group(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    let look = Look::of(ui);
    let text = ui.painter().layout_no_wrap(title.to_owned(), FontId::proportional(TEXT), look.text);
    let known = width(ui);
    let origin = ui.cursor().min;
    let half = (text.size().y / 2.).round();
    let inside = Rect::from_min_size(origin + vec2(6., text.size().y + 4.), vec2(known - 12., f32::INFINITY));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inside).layout(Layout::top_down(Align::Min)));
    child.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    add(&mut child);
    let used = child.min_rect();
    let wide = known.max(used.width() + 12.).max(text.size().x + 20.);
    let frame = Rect::from_min_max(origin + vec2(0., half), pos2(origin.x + known, used.bottom() + 6.));
    ui.painter().rect_stroke(frame, 4., Stroke::new(1., look.line), StrokeKind::Inside);
    let at = origin + vec2(8., 0.);
    ui.painter().rect_filled(Rect::from_min_size(at - vec2(3., 0.), text.size() + vec2(6., 0.)), 0., look.panel);
    ui.painter().galley(at, text, look.text);
    ui.allocate_rect(Rect::from_min_max(origin, frame.max), Sense::hover());
    ui.data_mut(|d| d.insert_temp(width_key(), width_or(d.get_temp(width_key()), wide)));
    ui.add_space(6.);
}
fn width_or(known: Option<f32>, wide: f32) -> f32 {
    known.map_or(wide, |k| k.max(wide))
}

/// How wide the column of labels is: the longest of them and 10.
pub(super) fn column(ui: &Ui, labels: &[impl AsRef<str>]) -> f32 {
    let font = FontId::proportional(TEXT);
    let widest = labels
        .iter()
        .map(|l| ui.painter().layout_no_wrap(l.as_ref().to_owned(), font.clone(), Color32::WHITE).size().x)
        .fold(0., f32::max);
    widest + 10.
}

/// A label in its column, then what `add` puts beside it.
pub(super) fn row<R>(ui: &mut Ui, column: f32, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(column, 27.), Sense::hover());
        let color = if ui.is_enabled() { Look::of(ui).text } else { Look::of(ui).menu_disabled() };
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, label, FontId::proportional(TEXT), color);
        add(ui)
    })
    .inner
}

/// `TextInput` with its unit inside.
pub(super) fn text(ui: &mut Ui, value: &mut String, unit: &str) -> Response {
    let response = crate::controls::field(ui, value, FIELD);
    if !ui.is_sizing_pass() && ui.is_enabled() && ui.data_mut(|d| d.remove_temp::<()>(focus_key())).is_some() {
        crate::controls::select_all(ui, &response, value);
    }
    let at = response.rect.right_center() - vec2(6., 0.);
    let color = Look::of(ui).menu_disabled();
    ui.painter().text(at, Align2::RIGHT_CENTER, unit, FontId::proportional(TEXT - 1.), color);
    response
}

/// A field for a number. What is not a number counts as -1, which no test accepts.
pub(super) fn number(ui: &mut Ui, value: &mut f64, unit: &str) -> Response {
    typed(ui, value, unit, value.to_string())
}
/// A [`number`] shown with three decimals, as `%.3f`.
pub(super) fn fraction(ui: &mut Ui, value: &mut f64, unit: &str) -> Response {
    typed(ui, value, unit, format!("{value:.3}"))
}
fn typed(ui: &mut Ui, value: &mut f64, unit: &str, written: String) -> Response {
    let id = ui.next_auto_id();
    let typed = ui.data(|d| d.get_temp::<String>(id));
    let mut shown = typed.unwrap_or(written);
    let response = text(ui, &mut shown, unit);
    if response.changed() {
        *value = shown.trim().parse().ok().filter(|v: &f64| v.is_finite()).unwrap_or(-1.);
    }
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, shown));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
    response
}

/// `RadioGroup` in columns, filled row by row.
pub(super) fn radios(ui: &mut Ui, salt: &str, columns: usize, names: &[impl AsRef<str>], at: &mut usize) -> bool {
    let mut changed = false;
    egui::Grid::new(salt).spacing(vec2(16., 4.)).min_row_height(26.).min_col_width(0.).show(ui, |ui| {
        for (i, name) in names.iter().enumerate() {
            changed |= crate::controls::radio_value(ui, at, i, name.as_ref()).changed();
            if i % columns == columns - 1 {
                ui.end_row();
            }
        }
    });
    changed
}

/// The wiki button on the left and OK on the right.
pub(super) fn footer(ui: &mut Ui, wiki: (&str, &str), icon: Option<egui::Image<'static>>, ok: (bool, &str)) -> bool {
    let mut pressed = false;
    let area = vec2(width(ui), 36.);
    ui.allocate_ui_with_layout(area, Layout::left_to_right(Align::Center), |ui| {
        let (rect, response) = ui.allocate_exact_size(vec2(24., 24.), Sense::click());
        ui.painter().circle_filled(rect.center(), 12., TEAL);
        if let Some(icon) = icon {
            icon.paint_at(ui, Rect::from_center_size(rect.center(), vec2(15., 15.)));
        }
        let (url, hint) = wiki;
        if response.tip(format!("{hint}\n{url}")).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            pressed = crate::controls::main(ui, ok.0, ok.1).clicked();
        });
    });
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_a_number_is_refused() {
        let ctx = egui::Context::default();
        let mut value = 5.;
        let run = |events: Vec<egui::Event>, value: &mut f64| {
            let input = egui::RawInput { events, ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| number(ui, value, "mm").request_focus());
            });
        };
        run(vec![], &mut value);
        run(vec![egui::Event::Text("x".into())], &mut value);
        assert_eq!(value, -1.);
    }
}
