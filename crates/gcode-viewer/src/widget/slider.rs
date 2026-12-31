//! IMSlider::render. Coordinates are in canvas points, before display DPI scaling.
use egui::{Align2, Color32, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

pub const SCALE: f32 = 0.6;
pub const VERTICAL_SLIDER_WINDOW_WIDTH: f32 = 164.;
const HORIZONTAL_SLIDER_WINDOW_HEIGHT: f32 = 64.;
const GROOVE_WIDTH: f32 = 12.;
const BRAND_COLOR: Color32 = Color32::from_rgb(0, 150, 136);
const HANDLE_RADIUS: f32 = 12. * SCALE;
const INSET: f32 = (20. + 56. / 4.) * SCALE;
#[derive(Clone, Copy)]
pub struct Rail {
    start: Pos2,
    end: Pos2,
    /// Where the pointer works.
    hit: Rect,
    max: usize,
    vertical: bool,
    /// Two handles stay this far apart when they are at the same layer.
    apart: f32,
    /// The handle whose places are asked for: 0 is the lower one.
    handle: usize,
}
impl Rail {
    pub fn layers(r: Rect, max: usize, single: bool) -> Self {
        let x = r.right() - INSET;
        let dy = (0.4 * r.height() - 78. * SCALE).max(1.);
        let size = vec2((VERTICAL_SLIDER_WINDOW_WIDTH - 35.) * SCALE, 0.8 * r.height());
        let hit = Rect::from_min_size(pos2(r.right() - size.x, r.center().y - size.y / 2.), size);
        let (start, end) = (pos2(x, r.center().y + dy), pos2(x, r.center().y - dy));
        let apart = if single { 0. } else { HANDLE_RADIUS.min(dy) };
        Self { start, end, hit, max, vertical: true, apart, handle: 1 }
    }
    pub fn moves(r: Rect, max: usize) -> Self {
        let margin = (113. * SCALE).max(0.2 * r.width());
        let y = r.bottom() - INSET;
        let x = r.left() + margin + 10. * SCALE;
        let (start, end) = (pos2(x, y), pos2((r.right() - margin - 100. * SCALE).max(x + 1.), y));
        let hit = Rect::from_two_pos(start, end).expand(HORIZONTAL_SLIDER_WINDOW_HEIGHT * SCALE * 0.5);
        Self { start, end, hit, max, vertical: false, apart: 0., handle: 1 }
    }
    pub fn of(self, handle: usize) -> Self {
        Self { handle, ..self }
    }
    fn track(&self) -> [Pos2; 2] {
        let up = vec2(0., self.apart);
        if self.handle == 1 { [self.start - up, self.end] } else { [self.start, self.end + up] }
    }
    pub fn at(&self, i: usize) -> Pos2 {
        let [start, end] = self.track();
        start.lerp(end, i as f32 / self.max.max(1) as f32)
    }
    pub fn value(&self, pos: Pos2) -> usize {
        let [start, end] = self.track();
        let d = end - start;
        ((pos - start).dot(d) / d.length_sq() * self.max as f32).round().clamp(0., self.max as f32) as usize
    }
    /// Whether the pointer is on the handle of a layer.
    pub fn on_handle(&self, pos: Pos2, i: usize) -> bool {
        Rect::from_center_size(self.at(i), egui::Vec2::splat(2. * HANDLE_RADIUS)).contains(pos)
    }
    /// The box of a command beside the slider.
    pub fn tick_box(&self, i: usize) -> Rect {
        Rect::from_center_size(self.at(i), vec2(52., 16.) * SCALE)
    }
    /// The one handle of the moves.
    pub fn draw(&self, ui: &mut Ui, range: &mut [usize; 2]) -> Response {
        let r = self.interact(ui, range, &mut false, true, &[]);
        self.paint_groove(ui);
        self.paint_range(ui, *range, &[]);
        self.paint_handles(ui, *range, false, true);
        r
    }
    /// A press moves the chosen handle, wherever it is. A press on a command goes to its layer.
    pub fn interact(
        &self,
        ui: &mut Ui,
        range: &mut [usize; 2],
        lower: &mut bool,
        single: bool,
        ticks: &[usize],
    ) -> Response {
        let r = ui.interact(self.hit, ui.id().with(("rail", self.vertical)), Sense::click_and_drag());
        let main = egui::PointerButton::Primary;
        let (started, held, pos) =
            ui.input(|i| (i.pointer.button_pressed(main), i.pointer.button_down(main), i.pointer.interact_pos()));
        let pressed = r.is_pointer_button_down_on() && held || r.dragged_by(main) || r.clicked();
        if pressed
            && started
            && !single
            && let Some(pos) = pos
        {
            for (k, &value) in range.iter().enumerate().rev() {
                if self.of(k).on_handle(pos, value) {
                    *lower = k == 0;
                }
            }
        }
        let index = usize::from(single || !*lower);
        if pressed && let Some(pos) = pos {
            let rail = self.of(index);
            let tick = ticks.iter().copied().find(|&i| rail.tick_box(i).contains(pos));
            range[index] = tick.unwrap_or_else(|| rail.value(pos));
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
        r
    }
    fn groove(&self) -> Rect {
        Rect::from_two_pos(self.start, self.end).expand(GROOVE_WIDTH * SCALE * 0.5)
    }
    pub fn paint_groove(&self, ui: &Ui) {
        let dark = ui.visuals().dark_mode;
        let bg = if dark { Color32::from_rgb(65, 65, 71) } else { Color32::WHITE };
        let groove = if dark { Color32::from_rgb(45, 45, 49) } else { Color32::from_gray(206) };
        let p = ui.painter();
        let rail = self.groove();
        p.rect_filled(rail.expand(6. * SCALE), 8., bg);
        p.rect_filled(rail, 4., groove);
        let inner = if dark { Color32::from_rgb(84, 84, 91) } else { Color32::from_gray(241) };
        p.rect_filled(rail.shrink(2. * SCALE), 3., inner);
    }
    /// The layers in view, or the filaments when they change: the first one and each change up from its layer.
    pub fn paint_range(&self, ui: &Ui, range: [usize; 2], filaments: &[(usize, Color32)]) {
        let p = ui.painter();
        let dark = ui.visuals().dark_mode;
        for &(layer, color) in filaments {
            let mut band = self.groove();
            let mut corners = egui::CornerRadius::same(4);
            if layer > 0 {
                band.max.y = self.at(layer).y;
                (corners.sw, corners.se) = (0, 0);
            }
            p.rect_filled(band, corners, color);
        }
        if !filaments.is_empty() {
            return;
        }
        let range_color = Color32::from_rgba_unmultiplied(0, 150, 136, if dark { 210 } else { 190 });
        p.rect_filled(
            Rect::from_two_pos(self.of(0).at(range[0]), self.of(1).at(range[1])).expand(8. * SCALE),
            6.,
            range_color,
        );
    }
    pub fn paint_handles(&self, ui: &Ui, range: [usize; 2], lower: bool, single: bool) {
        let index = usize::from(single || !lower);
        let bg = if ui.visuals().dark_mode { Color32::from_rgb(65, 65, 71) } else { Color32::WHITE };
        let p = ui.painter();
        // The chosen one lies on top.
        for i in [1 - index, index] {
            if i == 0 && (single || !self.vertical) {
                continue;
            }
            let center = self.of(i).at(range[i]);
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
    }
    /// The marks of a command, its word and its icon.
    pub fn paint_tick(&self, ui: &Ui, i: usize, word: &str, icon: Option<&egui::Image<'static>>) {
        let p = ui.painter();
        let at = self.at(i);
        self.paint_mark(ui, i);
        if let Some(icon) = icon {
            icon.paint_at(ui, Rect::from_min_size(at + vec2(16., -7.) * SCALE, vec2(14., 14.) * SCALE));
        }
        let galley = p.layout_no_wrap(word.to_owned(), FontId::proportional(super::legend::TEXT), Color32::WHITE);
        let size = galley.size() + vec2(8., 4.) * SCALE;
        let block = Rect::from_min_size(at - vec2(14. * SCALE + size.x, size.y / 2.), size);
        p.rect_filled(block, 2. * SCALE, Color32::from_rgb(255, 111, 0));
        p.galley(block.min + vec2(4., 2.) * SCALE, galley, Color32::WHITE);
    }
    /// The short lines left and right of a layer.
    pub fn paint_mark(&self, ui: &Ui, i: usize) {
        for side in [-1., 1.] {
            let center = self.at(i) + vec2(side * 18., -0.5) * SCALE;
            let mark = Rect::from_center_size(center, vec2(8., 1.) * SCALE);
            ui.painter().rect_filled(mark, 0., Color32::from_gray(144));
        }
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
            let [from, to] = self.track();
            let d = to - from;
            let moved = response.total_drag_delta().unwrap_or_default().dot(d) / d.length_sq().max(1.);
            // The original cuts the fraction off.
            *value = (start as f32 + moved * self.max as f32).clamp(0., self.max as f32) as usize;
        }
        if response.drag_stopped() {
            response.ctx.data_mut(|d| d.remove::<usize>(response.id.with("start")));
        }
    }
}
