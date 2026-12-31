//! IMSlider::render. Coordinates are in canvas points, before display DPI scaling.
use egui::{Align2, Color32, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

pub const SCALE: f32 = 0.6;
pub const VERTICAL_SLIDER_WINDOW_WIDTH: f32 = 164.;
const HORIZONTAL_SLIDER_WINDOW_HEIGHT: f32 = 64.;
const GROOVE_WIDTH: f32 = 12.;
const BRAND_COLOR: Color32 = Color32::from_rgb(0, 150, 136);
const HANDLE_RADIUS: f32 = 12. * SCALE;
const INSET: f32 = (20. + 56. / 4.) * SCALE;
pub struct Rail {
    start: Pos2,
    end: Pos2,
    max: usize,
    vertical: bool,
}
impl Rail {
    pub fn layers(r: Rect, max: usize) -> Self {
        let x = r.right() - INSET;
        let dy = (0.4 * r.height() - 78. * SCALE).max(1.);
        Self { start: pos2(x, r.center().y + dy), end: pos2(x, r.center().y - dy), max, vertical: true }
    }
    pub fn moves(r: Rect, max: usize) -> Self {
        let margin = (113. * SCALE).max(0.2 * r.width());
        let y = r.bottom() - INSET;
        let x = r.left() + margin + 10. * SCALE;
        Self { start: pos2(x, y), end: pos2((r.right() - margin - 100. * SCALE).max(x + 1.), y), max, vertical: false }
    }
    pub fn at(&self, i: usize) -> Pos2 {
        self.start.lerp(self.end, i as f32 / self.max.max(1) as f32)
    }
    fn value(&self, pos: Pos2) -> usize {
        let d = self.end - self.start;
        ((pos - self.start).dot(d) / d.length_sq() * self.max as f32).round().clamp(0., self.max as f32) as usize
    }
    pub fn draw(&self, ui: &mut Ui, range: &mut [usize; 2], lower: &mut bool, single: bool) -> Response {
        let rect = Rect::from_two_pos(self.start, self.end);
        let hit = rect.expand(if self.vertical { 14. } else { HORIZONTAL_SLIDER_WINDOW_HEIGHT * SCALE * 0.5 });
        let r = ui.interact(hit, ui.id().with(("rail", self.vertical)), Sense::click_and_drag());
        if self.vertical
            && !single
            && (r.drag_started() || r.clicked() || r.secondary_clicked())
            && let Some(pos) = ui.input(|i| i.pointer.press_origin().or(i.pointer.hover_pos()))
        {
            *lower = self.value(pos).abs_diff(range[0]) < self.value(pos).abs_diff(range[1]);
        }
        let index = usize::from(single || !*lower);
        if (r.clicked() || r.dragged() || r.secondary_clicked())
            && let Some(pos) = r.interact_pointer_pos()
        {
            range[index] = self.value(pos);
        }
        if r.hovered() {
            ui.input_mut(|i| {
                let delta = i.raw_scroll_delta.x + i.raw_scroll_delta.y;
                if delta != 0. {
                    let step = if i.modifiers.command || i.modifiers.shift { 5 } else { 1 };
                    range[index] = range[index].saturating_add_signed(delta.signum() as isize * step).min(self.max);
                    i.smooth_scroll_delta = egui::Vec2::ZERO;
                    i.raw_scroll_delta = egui::Vec2::ZERO;
                }
            });
        }
        if single && self.vertical {
            range[0] = range[1];
        }
        if range[0] > range[1] {
            range[1 - index] = range[index];
        }
        let dark = ui.visuals().dark_mode;
        let bg = if dark { Color32::from_rgb(65, 65, 71) } else { Color32::WHITE };
        let groove = if dark { Color32::from_rgb(45, 45, 49) } else { Color32::from_gray(206) };
        let p = ui.painter();
        let rail = Rect::from_two_pos(self.start, self.end).expand(GROOVE_WIDTH * SCALE * 0.5);
        p.rect_filled(rail.expand(6. * SCALE), 8., bg);
        p.rect_stroke(rail, 4., Stroke::new(SCALE, groove), StrokeKind::Inside);
        p.rect_filled(rail.shrink(2. * SCALE), 3., groove);
        let range_color = Color32::from_rgba_unmultiplied(0, 150, 136, if dark { 210 } else { 190 });
        p.rect_filled(Rect::from_two_pos(self.at(range[0]), self.at(range[1])).expand(8. * SCALE), 6., range_color);
        for (i, &value) in range.iter().enumerate() {
            if i == 0 && (single || !self.vertical) {
                continue;
            }
            let center = self.at(value);
            p.circle(center, HANDLE_RADIUS, BRAND_COLOR, Stroke::new(2. * SCALE, bg));
            if i == index {
                p.circle_stroke(center, HANDLE_RADIUS + 2. * SCALE, Stroke::new(2. * SCALE, BRAND_COLOR));
                if self.vertical {
                    for d in [vec2(0., 3.6), vec2(3.6, 0.)] {
                        p.line_segment([center - d, center + d], Stroke::new(1., bg));
                    }
                }
            }
        }
        r
    }
    pub fn label(&self, ui: &mut Ui, i: usize, text: String, offset: f32) -> Response {
        let pos = self.at(i);
        let font = FontId::proportional(super::legend::TEXT);
        let galley = ui.painter().layout_no_wrap(text.clone(), font, BRAND_COLOR);
        let rect = if self.vertical {
            Rect::from_center_size(pos + vec2(-44., offset), vec2(62., 38.))
        } else {
            Rect::from_min_size(pos + vec2(12., -10.), vec2(galley.size().x + 6., 20.))
        };
        let r = ui.allocate_rect(rect, Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::DragValue, ui.is_enabled(), &text));
        let p = ui.painter();
        let dark = ui.visuals().dark_mode;
        let bg = if dark { Color32::from_rgb(65, 65, 71) } else { Color32::WHITE };
        let border = if r.hovered() { BRAND_COLOR } else { Color32::from_gray(if dark { 100 } else { 206 }) };
        p.rect_filled(rect.translate(vec2(1.2, 1.2)), 3., Color32::from_black_alpha(if dark { 84 } else { 38 }));
        p.rect(rect, 3., bg, Stroke::new(SCALE, border), StrokeKind::Inside);
        if self.vertical {
            for (i, line) in text.lines().enumerate() {
                p.text(
                    rect.center() + vec2(0., if i == 0 { -9. } else { 9. }),
                    Align2::CENTER_CENTER,
                    line,
                    FontId::proportional(super::legend::TEXT),
                    BRAND_COLOR,
                );
            }
        } else {
            p.galley(rect.center() - galley.size() / 2., galley, BRAND_COLOR);
        }
        r
    }
    pub fn drag_label(&self, response: &Response, value: &mut usize) {
        if response.dragged() {
            let id = response.id.with("start");
            let start = response.ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || *value));
            *value = self.value(self.at(start) + response.total_drag_delta().unwrap_or_default());
        }
        if response.drag_stopped() {
            response.ctx.data_mut(|d| d.remove::<usize>(response.id.with("start")));
        }
    }
}
