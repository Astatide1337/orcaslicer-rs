//! The window: `SpeedDialDialog.cpp` and the drawing half of `speeddial.js` and its style sheet.
use super::*;

const WIDTH: f32 = 540.;
const ROW: f32 = 44.;
const HEADING: f32 = 30.;
const LIST: f32 = 5.3 * ROW + 4.;
/// Seconds that the pointer rests on a row before the footer describes it.
const REST: f64 = 0.15;
const REST_LIMIT: f64 = 1.;
const JITTER: f32 = 6.;
const DOUBLE_CLICK: f64 = 0.5;

/// What the user did in this frame.
enum Event {
    Run(usize, String),
    Pin(usize),
    Swap(String, String),
    Wiki(usize),
    Expand,
    Close,
}

fn marked(ui: &Ui, text: &str, ranges: Option<&search::Ranges>, size: f32, color: Color32) -> text::LayoutJob {
    let wrap = text::TextWrapping::truncate_at_width(f32::INFINITY);
    let mut job = text::LayoutJob { wrap, ..Default::default() };
    let plain = TextFormat { font_id: FontId::proportional(size), color, ..Default::default() };
    let warn = ui.visuals().warn_fg_color;
    let hit = TextFormat { color: warn, background: warn.gamma_multiply(0.18), ..plain.clone() };
    // The ranges count UTF-16 units.
    let (mut unit, mut from, mut inside) = (0, 0, false);
    for (at, c) in text.char_indices() {
        let now = ranges.is_some_and(|r| r.iter().any(|r| (r[0]..r[1]).contains(&unit)));
        if now != inside {
            job.append(&text[from..at], 0., if inside { hit.clone() } else { plain.clone() });
            (from, inside) = (at, now);
        }
        unit += c.len_utf16();
    }
    job.append(&text[from..], 0., if inside { hit } else { plain });
    job
}
/// Draws text in one line from the left. Returns where it ends.
fn line(ui: &Ui, mut job: text::LayoutJob, at: Pos2, right: f32) -> f32 {
    job.wrap = text::TextWrapping::truncate_at_width((right - at.x).max(0.));
    let text = ui.fonts_mut(|f| f.layout_job(job));
    let width = text.size().x;
    ui.painter().galley(at, text, ui.visuals().text_color());
    at.x + width
}

impl Dial {
    fn visible_rows(&mut self, names: &Names) -> usize {
        if self.phase != Phase::Actions {
            return 0;
        }
        if self.rows.as_ref().is_none_or(|(query, _)| *query != self.query) {
            let rows = if self.query.trim().is_empty() {
                search::grouped(&self.actions, &self.recent, names)
            } else {
                self.index.search(&self.actions, &self.query)
            };
            self.rows = Some((self.query.clone(), rows));
            (self.hover, self.resting) = (None, None);
        }
        self.rows.as_ref().map_or(0, |r| r.1.len())
    }
    fn set_phase(&mut self, phase: Phase, now: f64) {
        self.phase = phase;
        self.entered = now;
        self.reset();
    }
    fn reset(&mut self) {
        self.query.clear();
        self.selected = (Zone::List, 0);
        (self.hover, self.resting) = (None, None);
        self.reveal = true;
    }
    fn selected_action(&self) -> Option<usize> {
        match self.selected {
            (Zone::Favourites, i) => self.find(self.favourites.get(i)?),
            (Zone::List, i) => Some(self.rows.as_ref()?.1.get(i)?.action),
        }
    }
    /// The action that the footer describes.
    fn described(&self) -> Option<usize> {
        (self.phase == Phase::Actions).then(|| self.hover.or_else(|| self.selected_action())).flatten()
    }
    fn activate(&mut self, action: usize, now: f64) -> Option<Event> {
        match self.actions[action].input {
            Input::Percent => self.set_phase(Phase::Percent, now),
            Input::Tab => self.set_phase(Phase::Tabs, now),
            Input::None => return Some(Event::Run(action, String::new())),
        }
        None
    }
    fn second_phase(&self, input: Input, param: String) -> Option<Event> {
        Some(Event::Run(self.actions.iter().position(|a| a.input == input)?, param))
    }
    /// The footer follows a pointer that rests, so that it can cross other rows on its way there.
    fn hovered(&mut self, action: usize, ctx: &Context) {
        let (now, at) = ctx.input(|i| (i.time, i.pointer.latest_pos().unwrap_or_default()));
        if !ctx.input(|i| i.pointer.delta() != Vec2::ZERO) {
            return;
        }
        match &mut self.resting {
            Some((waiting, _, moved, from)) if *waiting == action => {
                if from.distance(at) >= JITTER {
                    (*moved, *from) = (now, at);
                }
            }
            _ if self.hover == Some(action) => self.resting = None,
            _ => self.resting = Some((action, now, now, at)),
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(REST));
    }
    fn settle(&mut self, now: f64) {
        if let Some((action, since, moved, _)) = self.resting
            && (now - moved >= REST || now - since >= REST_LIMIT)
        {
            (self.hover, self.resting) = (Some(action), None);
        }
    }
    fn keys(&mut self, ui: &Ui, rows: usize, completion: Option<&str>, tabs: &[(String, String)]) -> Option<Event> {
        let now = ui.input(|i| i.time);
        let press = |mods: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(mods, key));
        let actions = self.phase == Phase::Actions;
        if press(Modifiers::NONE, Key::F1) && actions {
            match self.described() {
                Some(i) if !self.actions[i].wiki.is_empty() => return Some(Event::Wiki(i)),
                _ => self.hint = Some(("No wiki page for this action".into(), now)),
            }
        }
        if let Some(rest) = completion
            && press(Modifiers::NONE, Key::Tab)
        {
            self.query.push_str(rest);
            self.selected = (Zone::List, 0);
            self.cursor_end = true;
        }
        if actions && press(Modifiers::COMMAND, Key::B) {
            return self.selected_action().map(Event::Pin);
        }
        if actions {
            let digits = [
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
                Key::Num0,
            ];
            for (id, key) in self.favourites.clone().iter().zip(digits) {
                if press(Modifiers::ALT, key)
                    && let Some(action) = self.find(id)
                {
                    return self.activate(action, now);
                }
            }
        }
        let mut steps = vec![(Key::ArrowDown, Step::Down), (Key::ArrowUp, Step::Up)];
        if self.selected.0 == Zone::Favourites {
            steps.extend([(Key::ArrowLeft, Step::Left), (Key::ArrowRight, Step::Right)]);
        }
        for (key, step) in steps {
            if self.phase != Phase::Percent && press(Modifiers::NONE, key) {
                let favourites = if actions { self.favourites.len() } else { 0 };
                self.selected = search::step(self.selected, step, rows, favourites);
                (self.hover, self.resting, self.reveal) = (None, None, true);
            }
        }
        if press(Modifiers::NONE, Key::Enter) {
            return match self.phase {
                Phase::Actions => self.selected_action().and_then(|i| self.activate(i, now)),
                Phase::Tabs => self.second_phase(Input::Tab, tabs.get(self.selected.1)?.0.clone()),
                Phase::Percent => {
                    let percent: f64 = self.query.trim().parse().ok().filter(|p| (0. ..=100.).contains(p))?;
                    self.second_phase(Input::Percent, percent.to_string())
                }
            };
        }
        if press(Modifiers::NONE, Key::Escape) {
            if !actions {
                self.set_phase(Phase::Actions, 0.);
            } else if self.query.is_empty() {
                return Some(Event::Close);
            } else {
                self.reset();
            }
        }
        None
    }
}

impl App {
    fn dial_favourites(&mut self, ui: &mut Ui, d: &mut Dial) -> Option<Event> {
        let mut event = None;
        if d.selected.0 == Zone::Favourites {
            d.selected.1 = d.selected.1.min(d.favourites.len().saturating_sub(1));
            if let Some(i) = d.selected_action() {
                ui.small(&d.actions[i].title);
            }
        }
        ui.horizontal(|ui| {
            for (i, id) in d.favourites.clone().into_iter().enumerate() {
                let Some(action) = d.find(&id) else { continue };
                let icon = self.dial_icon(&d.actions[action].icon);
                let on = d.selected == (Zone::Favourites, i);
                let tile = ui.add(Button::opt_image_and_text(icon, None).min_size(Vec2::splat(36.)).selected(on));
                let slot = (i + 1) % 10;
                let corner = tile.rect.right_bottom() - vec2(3., 1.);
                let color = ui.visuals().weak_text_color();
                ui.painter().text(corner, Align2::RIGHT_BOTTOM, slot, FontId::proportional(9.), color);
                if tile.hovered() {
                    d.hovered(action, ui.ctx());
                }
                let place = self.tr("Favorite %s (%s)").replacen("%s", &(i + 1).to_string(), 1);
                let place = place.replacen("%s", &format!("Alt+{slot}"), 1);
                let badge = self.dial_badge(d, action).map(|b| format!(" ({b})")).unwrap_or_default();
                let tile = tile.tip(format!("{}{badge}\n{place}", d.actions[action].title));
                if tile.clicked() {
                    event = d.activate(action, ui.input(|i| i.time));
                }
                tile.context_menu(|ui| {
                    d.selected = (Zone::Favourites, i);
                    for (label, to) in [("Move left", i.checked_sub(1)), ("Move right", Some(i + 1))] {
                        let other = to.and_then(|to| d.favourites.get(to)).cloned();
                        if ui.add_enabled(other.is_some(), Button::new(self.tr(label))).clicked() {
                            d.selected.1 = to.unwrap_or_default();
                            event = other.map(|other| Event::Swap(id.clone(), other));
                            ui.close();
                        }
                    }
                    if ui.button(self.tr("Unpin")).clicked() {
                        event = Some(Event::Pin(action));
                        ui.close();
                    }
                });
            }
        });
        event
    }
    /// The mode that the user has to switch to for this setting.
    fn dial_badge(&self, d: &Dial, action: usize) -> Option<&str> {
        let mode = d.actions[action].mode;
        (mode > d.mode).then(|| self.cat.context("Settings Mode", mode_label(mode)))
    }
    fn dial_icon(&mut self, name: &str) -> Option<Image<'static>> {
        let name = if name.is_empty() { "action_default" } else { name };
        self.icon(name).or_else(|| self.icon("action_default"))
    }
    /// One row with its category line, name, mode and bookmark.
    fn dial_row(&mut self, ui: &mut Ui, d: &Dial, i: usize, rect: Rect) -> (Response, Response) {
        let row = &d.rows.as_ref().unwrap().1[i];
        let a = &d.actions[row.action];
        let response = ui.interact(rect, ui.id().with(("row", i)), Sense::click());
        let pin = Rect::from_center_size(rect.right_center() - vec2(20., 0.), Vec2::splat(24.));
        let pin = ui.interact(pin, ui.id().with(("pin", i)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{} {}", a.title, a.source)));
        let visuals = ui.visuals().clone();
        if d.selected == (Zone::List, i) {
            ui.painter().rect_filled(rect, 5., visuals.selection.bg_fill.gamma_multiply(0.25));
        } else if response.hovered() || pin.hovered() {
            ui.painter().rect_filled(rect, 5., visuals.widgets.hovered.weak_bg_fill.gamma_multiply(0.5));
        }
        let tile = Rect::from_center_size(rect.left_center() + vec2(22., 0.), Vec2::splat(20.));
        if let Some(icon) = self.dial_icon(&a.icon) {
            icon.paint_at(ui, tile);
        }
        let plugins = self.tr("Plugins");
        let (eyebrow, field) = search::eyebrow(a, row, &plugins);
        let at = |f| row.matched.as_ref().and_then(|m| m.get(&f));
        let shown = at(Field::Title).is_some() || at(field).is_some();
        let [crumb, name] = row.matched.as_ref().map_or([None, None], |m| search::english_hints(a, m, shown));
        let (weak, strong) = (visuals.weak_text_color(), visuals.text_color());
        let right = pin.rect.left() - 6.;
        let mut x = rect.left() + 44.;
        let top = rect.top() + 6.;
        x = line(ui, marked(ui, eyebrow, at(field), 10., weak), pos2(x, top), right) + 8.;
        if let Some((text, ranges)) = crumb {
            line(ui, marked(ui, text, Some(&ranges), 10., weak), pos2(x, top), right);
        }
        x = rect.left() + 44.;
        x = line(ui, marked(ui, &a.title, at(Field::Title), 13., strong), pos2(x, top + 14.), right) + 8.;
        if let Some((text, ranges)) = name {
            x = line(ui, marked(ui, text, Some(&ranges), 11., weak), pos2(x, top + 16.), right) + 8.;
        }
        if let Some(badge) = self.dial_badge(d, row.action) {
            line(ui, marked(ui, badge, None, 10., visuals.warn_fg_color), pos2(x, top + 17.), right);
        }
        let on = d.favourites.contains(&a.id);
        let c = pin.rect.center();
        let shape = [(-4., -6.), (4., -6.), (4., 6.), (0., 3.), (-4., 6.)].map(|(x, y)| c + vec2(x, y));
        let color = if on { visuals.selection.bg_fill } else { weak };
        if on {
            // The bookmark is not convex.
            let (left, right) = ([shape[0], shape[1], shape[3], shape[4]], [shape[1], shape[2], shape[3]]);
            ui.painter().add(Shape::convex_polygon(left.to_vec(), color, Stroke::NONE));
            ui.painter().add(Shape::convex_polygon(right.to_vec(), color, Stroke::NONE));
        }
        ui.painter().add(Shape::closed_line(shape.to_vec(), Stroke::new(1.2, color)));
        let tip = self.tr(if on { "Unpin from favorites (%s)" } else { "Pin to favorites (%s)" });
        (response, pin.tip(tip.replace("%s", "Ctrl+B")))
    }
    fn dial_list(&mut self, ui: &mut Ui, d: &mut Dial, names: &Names, recent: &str) -> Option<Event> {
        let mut event = None;
        let rows = &d.rows.as_ref()?.1;
        let (mut y, mut places, mut headings) = (0., vec![], vec![]);
        for i in 0..rows.len() {
            if d.query.trim().is_empty()
                && let Some(text) = search::heading(&d.actions, rows, i, names, recent)
            {
                headings.push((y, text.to_owned()));
                y += HEADING;
            }
            places.push(y);
            y += ROW;
        }
        let mut area = ScrollArea::vertical().id_salt("dial").max_height(LIST).auto_shrink([false, true]);
        if std::mem::take(&mut d.reveal) && d.selected.0 == Zone::List {
            let top = places.get(d.selected.1).copied().unwrap_or(0.);
            let now = ui.data(|m| m.get_temp::<f32>(Id::new("dial offset"))).unwrap_or(0.);
            // The heading of the first row stays in view.
            let first = if d.selected.1 == 0 { 0. } else { top };
            if first < now {
                area = area.vertical_scroll_offset(first);
            } else if top + ROW > now + LIST {
                area = area.vertical_scroll_offset(top + ROW - LIST);
            }
        }
        let output = area.show_viewport(ui, |ui, view| {
            let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), y), Sense::hover());
            let at = |y: f32, height| Rect::from_min_size(all.min + vec2(0., y), vec2(all.width() - 8., height));
            for (y, text) in headings.iter().filter(|h| h.0 + HEADING > view.min.y && h.0 < view.max.y) {
                let place = at(*y, HEADING).left_center() + vec2(8., 0.);
                let font = FontId::proportional(10.);
                ui.painter().text(place, Align2::LEFT_CENTER, text, font, ui.visuals().weak_text_color());
            }
            let from = places.partition_point(|y| y + ROW <= view.min.y);
            for i in (from..places.len()).take_while(|&i| places[i] < view.max.y) {
                let (row, pin) = self.dial_row(ui, d, i, at(places[i], ROW));
                let action = d.rows.as_ref().unwrap().1[i].action;
                if pin.clicked() {
                    event = Some(Event::Pin(action));
                } else if row.clicked() {
                    d.selected = (Zone::List, i);
                    event = Some(Event::Run(action, String::new()));
                } else if row.hovered() {
                    d.hovered(action, ui.ctx());
                }
            }
        });
        ui.data_mut(|m| m.insert_temp(Id::new("dial offset"), output.state.offset.y));
        match event {
            Some(Event::Run(action, _)) => d.activate(action, ui.input(|i| i.time)),
            event => event,
        }
    }
    /// The description of the selected or hovered action.
    fn dial_footer(&mut self, ui: &mut Ui, d: &mut Dial) -> Option<Event> {
        let i = d.described()?;
        let (tooltip, wiki) = (d.actions[i].tooltip.clone(), !d.actions[i].wiki.is_empty());
        if tooltip.is_empty() && !wiki {
            return None;
        }
        let mut event = None;
        ui.separator();
        let open = d.expanded || tooltip.is_empty();
        if open && !tooltip.is_empty() {
            ScrollArea::vertical().id_salt("detail").max_height(90.).show(ui, |ui| ui.small(&tooltip));
        }
        ui.horizontal(|ui| {
            if open && wiki && ui.link(RichText::new(self.tr("Wiki (F1)")).small()).clicked() {
                event = Some(Event::Wiki(i));
            }
            if !tooltip.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (sign, tip) = if d.expanded { ("⏷", "Hide details") } else { ("⏶", "Show details") };
                    if ui.small_button(sign).tip(self.tr(tip)).clicked() {
                        event = Some(Event::Expand);
                    }
                });
            }
        });
        event
    }
    fn dial_window(&mut self, ui: &mut Ui, d: &mut Dial) -> Option<Event> {
        ui.set_width(WIDTH);
        let now = ui.input(|i| i.time);
        d.settle(now);
        let texts = ["Plugins", "Other", "Recent"].map(|s| self.tr(s));
        let names = Names { plugins: &texts[0], other: &texts[1] };
        if let Some((text, since)) = &d.hint {
            ui.colored_label(ui.visuals().warn_fg_color, self.tr(text).replace("%s", "10"));
            if now - since > 2.5 {
                d.hint = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        let tabs: Vec<_> = if d.phase == Phase::Tabs {
            let tabs = self.tabs().into_iter().map(|(name, _)| (name.to_owned(), self.tr(name)));
            tabs.filter(|(id, title)| search::tab(id, title, id, &d.query).is_some()).collect()
        } else {
            vec![]
        };
        let rows = if d.phase == Phase::Tabs { tabs.len() } else { d.visible_rows(&names) };
        if d.selected.0 == Zone::List {
            d.selected.1 = d.selected.1.min(rows.saturating_sub(1));
        }
        let field = Id::new("dial query");
        let end = d.query.chars().count();
        if std::mem::take(&mut d.cursor_end) {
            let mut state = TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
            state.cursor.set_char_range(Some(text::CCursorRange::one(text::CCursor::new(end))));
            state.store(ui.ctx(), field);
        }
        let cursor = TextEdit::load_state(ui.ctx(), field).and_then(|s| s.cursor.char_range());
        let at_end = cursor.is_none_or(|c| c.primary.index == end && c.secondary.index == end);
        let typing = d.phase == Phase::Actions && at_end && !d.query.ends_with(char::is_whitespace);
        let completion = d.rows.as_ref().filter(|_| typing && !d.query.is_empty());
        let completion = completion.and_then(|(_, rows)| search::completion(&d.actions, rows, &d.query));
        let mut event = d.keys(ui, rows, completion.as_deref(), &tabs);
        let hint = match d.phase {
            Phase::Actions => self.tr("Search actions"),
            Phase::Percent => self.tr("Go to layer %% (0-100)").replace("%%", "%"),
            Phase::Tabs => self.tr("Go to tab"),
        };
        ui.horizontal(|ui| {
            let edit = TextEdit::singleline(&mut d.query).id(field).hint_text(hint).desired_width(WIDTH - 40.);
            let output = edit.font(FontId::proportional(15.)).margin(vec2(8., 6.)).show(ui);
            output.response.request_focus();
            if output.response.changed() {
                d.selected = (Zone::List, 0);
                d.reveal = true;
            }
            if let Some(rest) = &completion {
                let place = output.galley_pos + vec2(output.galley.size().x, 0.);
                let color = ui.visuals().weak_text_color();
                ui.painter().text(place, Align2::LEFT_TOP, rest, FontId::proportional(15.), color);
            }
            if !d.query.is_empty() && ui.button("✕").tip(self.tr("Clear")).clicked() {
                d.reset();
            }
        });
        let count = |text: String, n: usize| text.replacen("%s", &n.to_string(), 1);
        let query = d.query.trim().to_owned();
        match d.phase {
            Phase::Actions => {
                let rows = d.visible_rows(&names);
                if !d.favourites.is_empty() {
                    event = self.dial_favourites(ui, d).or(event);
                }
                if rows == 0 {
                    let text = if query.is_empty() { "No actions yet" } else { "No actions match (Total: %s)" };
                    ui.label(count(self.tr(text), d.actions.len()));
                } else {
                    if !query.is_empty() {
                        ui.small(count(self.tr("Matching actions: %s"), rows));
                    }
                    event = self.dial_list(ui, d, &names, &texts[2]).or(event);
                }
                event = self.dial_footer(ui, d).or(event);
            }
            Phase::Percent if query.is_empty() => {
                ui.label(self.tr("Enter a layer percentage (0-100)"));
            }
            Phase::Percent => {
                let text = self.tr("Go to %s%% of the layer range").replacen("%s", &query, 1);
                ui.label(text.replace("%%", "%"));
            }
            Phase::Tabs if tabs.is_empty() => {
                ui.label(self.tr(if query.is_empty() { "No tabs" } else { "No tabs match" }));
            }
            Phase::Tabs => {
                let text = if query.is_empty() { "Tabs: %s" } else { "Matching tabs: %s" };
                ui.small(count(self.tr(text), tabs.len()));
                for (i, (id, title)) in tabs.iter().enumerate() {
                    let label = search::tab_title(id, title);
                    let mut job = marked(ui, &label, None, 13., ui.visuals().text_color());
                    if let Some(Some(ranges)) = search::tab(id, title, id, &query) {
                        let hint = marked(
                            ui,
                            &format!("  {id}"),
                            Some(&ranges.iter().map(|r| [r[0] + 2, r[1] + 2]).collect()),
                            11.,
                            ui.visuals().weak_text_color(),
                        );
                        for part in hint.sections {
                            job.append(&hint.text[part.byte_range], 0., part.format);
                        }
                    }
                    let row = ui.selectable_label(d.selected == (Zone::List, i), job);
                    if row.clicked() && now - d.entered >= DOUBLE_CLICK {
                        event = d.second_phase(Input::Tab, id.clone());
                    }
                }
            }
        }
        event
    }
    pub(crate) fn speed_dial(&mut self, ctx: &Context) {
        let Some(mut d) = self.prepare.dial.take() else { return };
        if let Some((action, param)) = d.question.take() {
            return self.dial_question(ctx, d, action, param);
        }
        // The window stands where a full one would be centered.
        let top = (ctx.content_rect().height() - 282.) / 2.;
        let area = Modal::default_area(Id::new("speed dial")).anchor(Align2::CENTER_TOP, vec2(0., top.max(0.)));
        let modal = Modal::new(Id::new("speed dial")).area(area).show(ctx, |ui| self.dial_window(ui, &mut d));
        let mut close = modal.backdrop_response.clicked();
        match modal.inner {
            Some(Event::Close) => close = true,
            Some(Event::Run(i, param)) => {
                if d.actions[i].mode > d.mode {
                    d.question = Some((i, param));
                } else {
                    return self.run_action(&d.actions[i], &param, ctx);
                }
            }
            Some(Event::Pin(i)) => {
                let id = &d.actions[i].id;
                if self.desktop.set_favourite(id, !d.favourites.contains(id)) {
                    d.favourites = self.desktop.favourites();
                    if d.favourites.is_empty() && d.selected.0 == Zone::Favourites {
                        d.selected = (Zone::List, 0);
                    }
                } else {
                    d.hint = Some(("Favorites are full (%s max)".into(), ctx.input(|i| i.time)));
                }
            }
            Some(Event::Swap(a, b)) => {
                self.desktop.swap_favourites(&a, &b);
                d.favourites = self.desktop.favourites();
            }
            Some(Event::Wiki(i)) => {
                let url = format!("https://www.orcaslicer.com/wiki/{}", d.actions[i].wiki);
                ctx.open_url(OpenUrl::new_tab(url));
                close = true;
            }
            Some(Event::Expand) => {
                d.expanded ^= true;
                self.desktop.set_dial("tooltip_expanded", &json!(d.expanded));
            }
            None => {}
        }
        if !close {
            self.prepare.dial = Some(d);
        }
    }
    /// A setting above the user's mode: asks before it switches the mode.
    fn dial_question(&mut self, ctx: &Context, mut d: Box<Dial>, action: usize, param: String) {
        let a = &d.actions[action];
        let name = |mode| self.cat.context("Settings Mode", mode_label(mode)).to_owned();
        let developer = a.mode == Mode::Develop;
        let (title, text) = if developer {
            ("Developer setting", "\"%s\" is a Developer setting. Enable Developer mode to edit it?")
        } else {
            ("Switch settings mode", "\"%s\" is a %s setting. Switch from %s mode to %s mode to edit it?")
        };
        let parts = [a.title.clone(), name(a.mode), name(d.mode), name(a.mode)];
        let text = parts.iter().fold(self.tr(text), |text, part| text.replacen("%s", part, 1));
        let mut answer = None;
        let modal = Modal::new(Id::new("dial mode")).show(ctx, |ui| {
            ui.set_max_width(420.);
            crate::controls::title(ui, self.tr(title));
            ui.label(text);
            crate::controls::answers(ui, |ui| {
                for (label, yes) in [("OK", true), ("Cancel", false)] {
                    let r = if yes {
                        crate::controls::main(ui, true, self.tr(label))
                    } else {
                        crate::controls::other(ui, true, self.tr(label))
                    };
                    if r.clicked() {
                        answer = Some(yes);
                    }
                }
            });
        });
        match answer.or(modal.should_close().then_some(false)) {
            Some(true) => {
                self.desktop.select_mode(a.mode);
                self.settings.mode = self.desktop.effective_mode();
                self.run_action(a, &param, ctx);
            }
            Some(false) => {}
            None => {
                d.question = Some((action, param));
                self.prepare.dial = Some(d);
            }
        }
    }
}
