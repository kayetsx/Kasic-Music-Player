//! What the window shows. Drawing only reads; clicks come back as an [Act].
pub mod settings;
use crate::{Act, App, EXPLORE, HOME, Side, View, account, chords::{Chord, moved, name, shape}, lyrics::Line, session, shuffle, yt::{Chip, Item, Kind, Page, Place, Shelf, Song}};
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Frame, Galley, Key, Layout, Margin, Painter, Panel, Pos2, Popup, Rect, Response,
    RichText, ScrollArea, Sense, Slider, Stroke, TextEdit, Ui, UiBuilder, ViewportCommand, WidgetInfo, Role, pos2, epaint::text::VariationCoords, text::{CCursor, LayoutJob}, vec2};
use std::{sync::{Arc, LazyLock, atomic::{AtomicU8, Ordering::Relaxed}}, time::Duration};

/// 0 for dark, 255 for light, between while one fades into the other. Set by [colors]; read by every colour below.
static LIGHT: AtomicU8 = AtomicU8::new(0);
fn light() -> f32 { LIGHT.load(Relaxed) as f32 / 255.0 }
fn tone(dark: u8, bright: u8) -> Color32 { Color32::from_gray(egui::lerp(dark as f32..=bright as f32, light()).round() as u8) }

/// Seconds a movement takes: none when "Animation effects" is off in Windows.
pub fn pace(seconds: f32) -> f32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    static MOVES: LazyLock<bool> = LazyLock::new(|| {
        let mut on = 1i32;
        // SAFETY: Windows writes one BOOL
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
        on != 0
    });
    if *MOVES { seconds } else { 0.0 }
}

/// 0 to 1 and back, as `on` changes.
pub fn glide(ctx: &egui::Context, id: egui::Id, on: bool, seconds: f32) -> f32 { ctx.animate_bool_with_time_and_easing(id, on, pace(seconds), egui::emath::easing::cubic_out) }
fn hot(ui: &Ui, r: &Response, on: bool) -> f32 { glide(ui.ctx(), r.id.with("hot"), on, 0.15) }

/// 0 to 1, starting over whenever `what` is something new: for things that take another's place.
fn appear(ui: &Ui, spot: impl std::hash::Hash + std::fmt::Debug, what: impl std::hash::Hash + std::fmt::Debug, seconds: f32) -> f32 {
    let (id, what, now) = (egui::Id::unique(("appear", spot)), egui::Id::unique(what), ui.input(|i| i.time));
    let since = ui.data_mut(|d| {
        let (was, since) = d.get_temp::<(egui::Id, f64)>(id).filter(|(was, _)| *was == what).unwrap_or((what, now));
        d.insert_temp(id, (was, since));
        since
    });
    let done = if pace(seconds) == 0.0 { 1.0 } else { ((now - since) as f32 / seconds).min(1.0) };
    if done < 1.0 { ui.ctx().request_repaint() }
    egui::emath::easing::cubic_out(done)
}

// black and white only, as on the phone: the covers are the only colour
fn ink() -> Color32 { tone(0, 255) }
fn paper() -> Color32 { tone(255, 0) }
fn dim() -> Color32 { tone(158, 107) }
fn lift() -> Color32 { tone(17, 242) }
fn hover() -> Color32 { tone(30, 230) }
fn rule() -> Color32 { tone(38, 222) }
/// A cover that isn't here yet.
pub fn blank() -> Color32 { tone(26, 232) }
/// A see-through layer of text colour.
fn veil(alpha: u8) -> Color32 { Color32::from_white_alpha(alpha).lerp_to_gamma(Color32::from_black_alpha(alpha), light()) }

fn bold(size: f32) -> FontId { FontId::new(size, FontFamily::Name("bold".into())) }
fn body(size: f32) -> FontId { FontId::proportional(size) }

pub fn fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let grotesk = FontData::from_static(include_bytes!("../assets/grotesk.ttf"));
    let mut heavy = grotesk.clone();
    heavy.tweak.coords = VariationCoords::new([(b"wght", 750.0)]);
    fonts.font_data.insert("grotesk".into(), Arc::new(grotesk));
    fonts.font_data.insert("heavy".into(), Arc::new(heavy));
    fonts.font_data.insert("plex".into(), Arc::new(FontData::from_static(include_bytes!("../assets/plex_mono.ttf"))));
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let with = |first: &str| std::iter::once(first.to_string()).chain(fallback.clone()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Name("bold".into()), with("heavy"));
    fonts.families.insert(FontFamily::Proportional, with("grotesk"));
    fonts.families.insert(FontFamily::Monospace, with("plex"));
    fonts.font_data.insert("icons".into(), Arc::new(FontData::from_static(include_bytes!("../assets/icons.ttf"))));
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["icons".into()]);
    ctx.set_fonts(fonts);
}

/// `light` runs from 0 to 1.
pub fn colors(ctx: &egui::Context, light: f32) {
    LIGHT.store((light * light * (3.0 - 2.0 * light) * 255.0).round() as u8, Relaxed);
    ctx.set_theme(if light > 0.5 { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(egui::TextStyle::Body, body(15.0));
        s.text_styles.insert(egui::TextStyle::Button, body(15.0));
        s.animation_time = pace(0.22);
        s.interaction.selectable_labels = false;
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(14.0, 7.0);
        let v = &mut s.visuals;
        (v.panel_fill, v.window_fill, v.extreme_bg_color) = (ink(), lift(), lift());
        v.selection.bg_fill = tone(90, 200);
        v.selection.stroke = Stroke::new(1.0, paper());
        v.window_stroke = Stroke::new(1.0, rule());
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, rule());
        v.widgets.noninteractive.fg_stroke.color = paper();
        for (w, fill) in [(&mut v.widgets.inactive, lift()), (&mut v.widgets.hovered, hover()), (&mut v.widgets.active, rule()), (&mut v.widgets.open, hover())] {
            (w.bg_fill, w.weak_bg_fill, w.expansion, w.corner_radius) = (fill, fill, 0.0, CornerRadius::same(16));
            w.fg_stroke.color = paper();
            w.bg_stroke = Stroke::NONE;
        }
        v.widgets.inactive.bg_fill = veil(50);
        s.spacing.slider_rail_height = 3.0;
    });
}

/// One line of text, cut with "…" when it's too long.
fn one_line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.into(), font, color);
    (job.wrap.max_width, job.wrap.max_rows, job.wrap.break_anywhere) = (width.max(10.0), 1, true);
    ui.painter().layout_job(job)
}

fn line(ui: &Ui, at: Pos2, text: &str, font: FontId, color: Color32, width: f32) {
    let galley = one_line(ui, text, font, color, width);
    ui.painter().galley(at - vec2(0.0, galley.size().y / 2.0), galley, color);
}

/// White text, `light` of 255 strong, out of focus by `blur` points: many faint copies around the same spot.
fn soft(painter: &Painter, at: Pos2, galley: &Arc<Galley>, light: f32, blur: f32) {
    if blur < 0.2 { painter.galley(at, galley.clone(), Color32::from_white_alpha(light as u8)); return }
    const COPIES: usize = 18;
    let color = Color32::from_white_alpha((light * 1.5 / COPIES as f32).round().max(1.0) as u8);
    for i in 0..COPIES {
        // evenly spread over a disc (a sunflower's seeds)
        let away = egui::Vec2::angled(i as f32 * 2.4) * blur * 1.6 * ((i as f32 + 0.5) / COPIES as f32).sqrt();
        painter.galley(at + away, galley.clone(), color);
    }
}

/// The sung part of a line in full white, with a soft edge. `on` fades it all.
fn sing(ui: &Ui, at: Pos2, galley: &Arc<Galley>, text: &str, (from, to, part): (usize, usize, f32), on: f32) {
    let white = |light: f32| Color32::from_white_alpha((255.0 * light * on) as u8);
    if from == text.len() { ui.painter().galley(at, galley.clone(), white(1.0)); return }
    let spot = |byte: usize, next: bool| galley.pos_from_cursor(CCursor { index: text[..byte].chars().count().into(), prefer_next_row: next }).translate(at.to_vec2());
    // the word starts after its space, which may be on the row above
    let word = &text[from..to];
    let start = spot(from + word.len() - word.trim_start().len(), true);
    let end = spot(to, false);
    let end = if end.top() == start.top() { end.left() } else { at.x + galley.size().x };
    let edge = start.left() + (end - start.left()) * part;
    let within = |area: Rect| ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));

    within(Rect::everything_above(start.top())).galley(at, galley.clone(), white(1.0));
    let row = |left: f32, right: f32| Rect::from_x_y_ranges(left..=right, start.y_range());
    within(row(f32::NEG_INFINITY, edge)).galley(at, galley.clone(), white(1.0));
    if part > 0.0 {
        let step = start.height() * 0.06;
        for i in 0..6 { within(row(edge + step * i as f32, edge + step * (i + 1) as f32)).galley(at, galley.clone(), white(0.75 - 0.125 * i as f32)); }
    }
}

/// How to hold the chord now, and the ones coming.
fn chord_strip(ui: &Ui, top: Pos2, chords: Option<&[(Duration, Chord)]>, at: Duration) {
    let Some(chords) = chords else { ui.painter().text(top + vec2(0.0, 50.0), Align2::CENTER_CENTER, "Listening for chords…", body(14.0), Color32::from_white_alpha(150)); return };
    let now = chords.partition_point(|c| c.0 <= at).saturating_sub(1);
    for (i, (_, c)) in chords[now.min(chords.len())..].iter().filter(|c| c.1.is_some() || c.0 <= at).take(4).enumerate() {
        let left = top + vec2(-150.0 + 78.0 * i as f32, 0.0);
        let light = if i == 0 { 255 } else { 135 };
        match c { Some(c) => guitar(ui.painter(), left, *c, light), None => { ui.painter().text(left + vec2(33.0, 9.0), Align2::CENTER_CENTER, "–", bold(18.0), Color32::from_white_alpha(light)); } }
    }
}

/// A chord as guitar books draw it: six strings, four frets, and which finger goes where.
fn guitar(p: &Painter, at: Pos2, chord: u8, light: u8) {
    let (frets, fingers) = shape(chord);
    let (ink, thin) = (Color32::from_white_alpha(light), Color32::from_white_alpha(light / 2));
    let (string, fret) = (10.0, 16.0);
    let neck = Rect::from_min_size(at + vec2(8.0, 32.0), vec2(string * 5.0, fret * 4.0));
    p.text(pos2(neck.center().x, at.y + 9.0), Align2::CENTER_CENTER, name(chord), bold(18.0), ink);
    // open chords start at the nut, the others where the hand is
    let first = if frets.iter().any(|f| *f > 4) { frets.iter().filter(|f| **f > 0).min().copied().unwrap_or(1) } else { 1 };
    for i in 0..6 { p.vline(neck.left() + string * i as f32, neck.y_range(), Stroke::new(1.0, thin)); }
    for i in 0..5 { p.hline(neck.x_range(), neck.top() + fret * i as f32, Stroke::new(if i == 0 && first == 1 { 3.0 } else { 1.0 }, if i == 0 && first == 1 { ink } else { thin })); }
    if first > 1 { p.text(neck.left_top() + vec2(-6.0, fret / 2.0), Align2::RIGHT_CENTER, first, FontId::monospace(10.0), ink); }
    let spot = |i: usize, f: i8| neck.left_top() + vec2(string * i as f32, fret * ((f - first) as f32 + 0.5));
    // one finger over several strings
    let bar: Vec<usize> = (0..6).filter(|i| fingers[*i] == 1).collect();
    if bar.len() > 1 { p.line_segment([spot(bar[0], frets[bar[0]]), spot(bar[bar.len() - 1], frets[bar[0]])], Stroke::new(9.0, ink)); }
    for i in 0..6 {
        let over = pos2(neck.left() + string * i as f32, neck.top() - 7.0);
        match frets[i] {
            0 => { p.circle_stroke(over, 2.6, Stroke::new(1.0, ink)); }
            -1 => for d in [vec2(2.5, 2.5), vec2(2.5, -2.5)] { p.line_segment([over - d, over + d], Stroke::new(1.0, ink)); },
            f => {
                p.circle_filled(spot(i, f), 5.0, ink);
                p.text(spot(i, f), Align2::CENTER_CENTER, fingers[i], bold(8.0), Color32::BLACK.gamma_multiply(light as f32 / 255.0));
            }
        }
    }
}

/// Each chord above the word it comes with: the one already playing when the line starts, then every change until `end`.
#[expect(clippy::too_many_arguments)]
fn chords_over(painter: &Painter, at: Pos2, galley: &Arc<Galley>, text: &str, line: &Line, end: Duration, chords: &[(Duration, Chord)], size: f32, light: f32) {
    let start = line.at.unwrap_or_default();
    let first = chords.partition_point(|c| c.0 <= start).saturating_sub(1);
    let mut free = (f32::MIN, f32::MIN);
    for (when, c) in chords[first.min(chords.len())..].iter().take_while(|c| c.0 < end) {
        let Some(c) = c else { continue };
        let when = (*when).max(start);
        let letter = line.place(when).min(text.len());
        let index = text.char_indices().take_while(|(i, _)| *i < letter).count();
        let spot = galley.pos_from_cursor(CCursor { index: index.into(), prefer_next_row: true });
        let name = painter.layout_no_wrap(name(*c), bold(size * 0.5), Color32::PLACEHOLDER);
        // never over the one before
        let x = if spot.top() == free.0 { spot.left().max(free.1) } else { spot.left() };
        free = (spot.top(), x + name.size().x + size * 0.3);
        painter.galley(at + vec2(x, spot.top()), name, Color32::from_white_alpha(light as u8));
    }
}

/// Makes a painted area behave like a button, for the mouse, the keyboard and screen readers.
fn press(ui: &Ui, r: Response, name: &str) -> Response {
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    if r.has_focus() { ui.painter().rect_stroke(r.rect, 6.0, Stroke::new(2.0, paper()), egui::StrokeKind::Inside); }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// Code points in assets/icons.ttf (Phosphor Icons).
mod sign {
    pub const HOUSE: char = '\u{e000}';
    pub const HOUSE_FILL: char = '\u{e001}';
    pub const COMPASS: char = '\u{e002}';
    pub const COMPASS_FILL: char = '\u{e003}';
    pub const BACK: char = '\u{e004}';
    pub const FORWARD: char = '\u{e005}';
    pub const RELOAD: char = '\u{e006}';
    pub const LEFT: char = '\u{e007}';
    pub const RIGHT: char = '\u{e008}';
    pub const DOWN: char = '\u{e009}';
    pub const FIND: char = '\u{e00a}';
    pub const SHUFFLE: char = '\u{e00b}';
    pub const REPEAT: char = '\u{e00c}';
    pub const REPEAT_ONE: char = '\u{e00d}';
    pub const PREVIOUS: char = '\u{e00e}';
    pub const NEXT: char = '\u{e00f}';
    pub const PLAY: char = '\u{e010}';
    pub const PAUSE: char = '\u{e011}';
    pub const QUEUE: char = '\u{e012}';
    pub const LYRICS: char = '\u{e013}';
    pub const MORE: char = '\u{e014}';
    pub const SOUND: char = '\u{e015}';
    pub const MUTED: char = '\u{e016}';
    pub const LOGO: char = '\u{e017}';
    pub const DOWNLOAD: char = '\u{e018}';
    pub const PEOPLE: char = '\u{e019}';
    pub const LIBRARY: char = '\u{e01c}';
    pub const HEART: char = '\u{e01d}';
    pub const HEART_FILL: char = '\u{e01e}';
    pub const PERSON: char = '\u{e020}';
    pub const HISTORY: char = '\u{e021}';
    pub const GEAR: char = '\u{e023}';
    pub const PLAY_LINE: char = '\u{e024}';
    pub const SLIDERS: char = '\u{e025}';
    pub const SHIELD: char = '\u{e026}';
    pub const KEYBOARD: char = '\u{e027}';
    pub const WRENCH: char = '\u{e028}';
    pub const INFO: char = '\u{e029}';
    pub const CLOSE: char = '\u{e02a}';
}

fn draw(ui: &Ui, center: Pos2, sign: char, size: f32, color: Color32) {
    ui.painter().text(center, Align2::CENTER_CENTER, sign, FontId::new(size, FontFamily::Name("icons".into())), color);
}

/// An icon button; `on` marks what's switched on with a dot.
fn icon(ui: &mut Ui, sign: char, name: &str, enabled: bool, on: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(34.0, 34.0), if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, name));
    let (near, lit) = (hot(ui, &r, enabled && r.hovered()), glide(ui.ctx(), r.id.with("lit"), on, 0.2));
    if near > 0.0 { ui.painter().circle_filled(rect.center(), 17.0, lift().gamma_multiply(near)); }
    if r.has_focus() { ui.painter().circle_stroke(rect.center(), 16.0, Stroke::new(2.0, paper())); }
    draw(ui, rect.center(), sign, 20.0, if enabled { tone(180, 75).lerp_to_gamma(paper(), near.max(lit)) } else { tone(70, 195) });
    if lit > 0.0 { ui.painter().circle_filled(rect.center_bottom() + vec2(0.0, -1.0), 2.0 * lit, paper()); }
    r.on_hover_text(name).clicked()
}

struct Row<'a> { number: Option<usize>, title: &'a str, sub: &'a str, thumb: Option<&'a str>, round: bool, now: bool, song: Option<&'a Song> }

fn pill(ui: &mut Ui, text: &str, on: bool) -> bool {
    let (fill, ink) = if on { (paper(), ink()) } else { (lift(), paper()) };
    ui.add(egui::Button::new(RichText::new(text).font(bold(14.0)).color(ink)).fill(fill)).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// A line of a menu; `on` marks the one in use.
fn menu_item(ui: &mut Ui, name: &str, on: bool) -> bool {
    let text = one_line(ui, name, if on { bold(14.0) } else { body(14.0) }, paper(), 300.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    // egui measures a new menu first, then makes every line as wide as the widest
    let width = if ui.is_sizing_pass() { 170.0_f32.max(text.size().x + 24.0) } else { ui.available_width() };
    let (rect, r) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
    let r = press(ui, r, name);
    let near = hot(ui, &r, on || r.hovered());
    if near > 0.0 { ui.painter().rect_filled(rect, 8.0, if r.hovered() { rule() } else { hover() }.gamma_multiply(near)); }
    ui.painter().galley(pos2(rect.left() + 12.0, rect.center().y - text.size().y / 2.0), text, paper());
    r.clicked()
}

fn time(d: f32) -> String {
    let s = d as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

impl App {
    pub(crate) fn window(&mut self, ui: &mut Ui) -> Option<Act> {
        grip(ui, "top", 58.0); // under everything: the empty space around the search field
        let act = if self.web.is_some() { self.sign_in_page(ui); None } else { let act = self.content(ui); act.or(self.settings_sheet(ui)) };
        if self.on_stage() { grip(ui, "over the lyrics", 32.0) }
        self.toast(ui);
        frame(ui);
        act
    }

    fn content(&mut self, ui: &mut Ui) -> Option<Act> {
        let mut act = None;
        let stage = self.on_stage();
        // the cover's colours fade in over the page, and out again, behind the player bar too
        let deep = glide(ui.ctx(), ui.scope_id().with("deep"), stage, 0.35);
        if deep > 0.0 { self.scene(ui, deep) }
        let page = Frame::new().fill(ink().gamma_multiply(1.0 - deep));
        let mut playing = !self.queue.is_empty();
        Panel::bottom("bar").exact_size(84.0).resizable(false).show_separator_line(false).frame(page).show_collapsible(ui, &mut playing, |ui| act = self.bar(ui));
        if stage {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) { self.side = None }
            egui::CentralPanel::default().frame(Frame::new()).show(ui, |ui| { ui.multiply_opacity(deep); act = act.take().or(self.stage(ui)) });
            return act;
        }
        ui.multiply_opacity(1.0 - deep);
        let (mut together, mut queue) = (self.side == Some(Side::Together), self.side == Some(Side::Queue) && !self.queue.is_empty());
        // with little room the menu keeps only its icons
        let tight = ui.max_rect().width() - if together || queue { PANEL } else { 0.0 } < 860.0;
        let menu = egui::lerp(200.0..=68.0, glide(ui.ctx(), ui.scope_id().with("tight"), tight, 0.22));
        Panel::left("nav").exact_size(menu).resizable(false).frame(page.inner_margin(Margin::symmetric(12, 14))).show(ui, |ui| {
            let (logo, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
            draw(ui, logo.left_center() + vec2(22.0, 0.0), sign::LOGO, 28.0, paper());
            if menu > 150.0 { line(ui, logo.left_center() + vec2(42.0, 0.0), "Kasic", bold(23.0), paper(), 100.0) }
            ui.add_space(14.0);
            let tab = |v: &View| match &v.place { Place::Browse(b, _) if b == HOME || b == EXPLORE => Some(v.place.clone()), Place::Library | Place::Search(..) => Some(v.place.clone()), _ => None };
            let here = self.views.iter().rev().find_map(tab);
            let page = |id: &str| Place::Browse(id.into(), None);
            for (name, place, light, full) in [("Home", page(HOME), sign::HOUSE, sign::HOUSE_FILL), ("Explore", page(EXPLORE), sign::COMPASS, sign::COMPASS_FILL), ("Library", Place::Library, sign::LIBRARY, sign::LIBRARY)] {
                let on = match (&here, &place) { (Some(Place::Browse(a, _)), Place::Browse(b, _)) => a == b, (Some(a), b) => a == b, _ => false };
                if nav(ui, name, if on { full } else { light }, on).clicked() { act = Some(Act::Open(place)) }
            }
            // it opens a panel, not a page, so it's never marked as where you are
            let r = nav(ui, "Listen together", sign::PEOPLE, false);
            // a session goes on with its panel closed: say so
            if self.session.role.is_some() { ui.painter().circle_filled(r.rect.right_center() - vec2(4.0, 0.0), 3.0, paper()); }
            if r.clicked() { self.side = (!together).then_some(Side::Together) }

            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                if account::signed_in() {
                    let r = nav(ui, self.account.as_deref().unwrap_or("Your account"), sign::PERSON, false);
                    Popup::menu(&r).show(|ui| if menu_item(ui, "Sign out", false) { act = Some(Act::SignOut) });
                } else if nav(ui, "Sign in", sign::PERSON, false).clicked() { act = Some(Act::SignIn) }
                if nav(ui, "Settings", sign::GEAR, false).clicked() { self.open_settings() }
            });
        });
        let side = |id: &'static str| // below the window's own buttons
            Panel::right(id).exact_size(PANEL).resizable(false).frame(page.inner_margin(Margin { left: 16, right: 16, top: 50, bottom: 12 }));
        let aside = glide(ui.ctx(), ui.scope_id().with("aside"), together || queue, 0.22);
        side("together").show_collapsible(ui, &mut together, |ui| self.together_panel(ui));
        side("queue up").show_collapsible(ui, &mut queue, |ui| act = act.take().or(self.queue_list(ui)));
        egui::CentralPanel::default().frame(page).show(ui, |ui| {
            Frame::new().inner_margin(Margin { left: 18, right: 24, top: 14, bottom: 8 }).show(ui, |ui| ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if icon(ui, sign::BACK, "Back", self.views.len() > 1, false) { act = Some(Act::Leave) }
                if icon(ui, sign::FORWARD, "Forward", !self.ahead.is_empty(), false) { act = Some(Act::Forward) }
                if icon(ui, sign::RELOAD, "Reload", true, false) { act = Some(Act::Reload) }
                ui.add_space(8.0);
                let find = ui.add(TextEdit::singleline(&mut self.query).hint_text("Song, artist or album").desired_width(460.0_f32.min(ui.available_width() - 56.0 - (BUTTONS - 24.0) * (1.0 - aside))).margin(Margin { left: 40, right: 16, top: 9, bottom: 9 }));
                draw(ui, find.rect.left_center() + vec2(22.0, 0.0), sign::FIND, 17.0, dim());
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::F)) { find.request_focus() }
                if find.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.query.trim().is_empty() { act = Some(Act::Open(Place::Search(self.query.trim().into(), 0))) }
            }));
            act = act.take().or(self.page(ui));
        });
        act
    }

    fn page(&self, ui: &mut Ui) -> Option<Act> {
        let view = self.views.last()?;
        let mut act = None;
        ScrollArea::vertical().id_salt(view.id).auto_shrink(false).show(ui, |ui| Frame::new().inner_margin(Margin::symmetric(24, 8)).show(ui, |ui| {
            let near = appear(ui, "page", (view.id, view.page.is_some()), 0.3);
            ui.multiply_opacity(near);
            ui.add_space(12.0 * (1.0 - near));
            match &view.page {
                None => { if view.place == Place::Library { act = library(ui, self.saved.downloads.len()) } ui.add_space(80.0); ui.vertical_centered(|ui| ui.spinner()); }
                // the downloads play without internet
                Some(Err(e)) => { if view.place == Place::Library { act = library(ui, self.saved.downloads.len()) } ui.add_space(80.0); ui.vertical_centered(|ui| { ui.label(e); if pill(ui, "Try again", true) { act = Some(Act::Reload) } }); }
                Some(Ok(page)) => {
                    act = chips(ui, &page.chips);
                    if !page.title.is_empty() { act = act.take().or(self.header(ui, page)) }
                    if view.place == Place::Library { act = act.take().or(library(ui, self.saved.downloads.len())) }
                    else if view.place == Place::Downloads && page.shelves.is_empty() { ui.label(RichText::new("Downloads").font(bold(32.0))); ui.label(RichText::new("Nothing downloaded yet. Use a song's ··· button, or Download on an album or playlist: it then plays without internet.").color(dim())); }
                    else if page.shelves.is_empty() { ui.label(RichText::new("Nothing here.").color(dim())); }
                    // in an album or playlist the whole list plays; a song from Home or a search starts its own radio
                    let whole = match &view.place { Place::Browse(b, _) => b != HOME && b != EXPLORE, p => *p == Place::Downloads };
                    for (i, shelf) in page.shelves.iter().enumerate() {
                        let top = match shelf.items.as_slice() { [it] if i == 0 && matches!(view.place, Place::Search(_, 0)) => Some(it), _ => None };
                        if let Some(it) = top { act = act.take().or(self.top_result(ui, it)); continue }
                        // an album stays one long list; songs among other things share the width
                        act = act.take().or(self.shelf(ui, shelf, (view.id, i), whole, page.shelves.len() > 1))
                    }
                    if page.next.is_some() {
                        ui.add_space(24.0);
                        ui.vertical_centered(|ui| if let Some(Err(e)) = &view.more {
                            ui.label(e);
                            if pill(ui, "Try again", true) { act = Some(Act::More) }
                        } else {
                            // asked for a little before it's scrolled to
                            let near = ui.clip_rect().expand(600.0).intersects(ui.spinner().rect);
                            if near && view.more.is_none() && act.is_none() { act = Some(Act::More) }
                        });
                    }
                }
            }
            ui.add_space(24.0);
        }));
        act
    }

    fn header(&self, ui: &mut Ui, page: &Page) -> Option<Act> {
        let songs: Vec<Song> = page.shelves.iter().find(|s| s.kind == Kind::List)?.items.iter().filter_map(Item::song).collect();
        let wide = ui.available_width();
        let words = |ui: &mut Ui| {
            let mut act = None;
            let mut buttons = |ui: &mut Ui| if !songs.is_empty() {
                ui.horizontal(|ui| {
                    if pill(ui, "Play", true) { act = Some(Act::Play(songs.clone(), 0)) }
                    if pill(ui, "Shuffle", false) { let mut s = songs.clone(); shuffle(&mut s); act = Some(Act::Play(s, 0)) }
                    if songs.iter().any(|s| self.saved.download(&s.id).is_none()) && pill(ui, "Download", false) { act = Some(Act::Download(songs.clone())) }
                });
            };
            let title = |ui: &mut Ui| { ui.label(RichText::new(&page.title).font(bold((wide * 0.045).clamp(26.0, 44.0)))); };
            let about = |ui: &mut Ui| if !page.subtitle.is_empty() { ui.label(RichText::new(&page.subtitle).color(dim())); };
            // beside a cover they stand on its lower edge, so they're laid from there up
            if page.thumb.is_some() { buttons(ui); ui.add_space(8.0); about(ui); title(ui) } else { title(ui); about(ui); ui.add_space(8.0); buttons(ui) }
            act
        };
        let act = if page.thumb.is_some() {
            let side = (wide * 0.24).clamp(96.0, 232.0);
            let (all, _) = ui.allocate_exact_size(vec2(wide, side), Sense::hover());
            self.art.paint(ui, page.thumb.as_deref(), Rect::from_min_size(all.min, vec2(side, side)), false);
            let beside = Rect::from_min_max(all.min + vec2(side + 24.0, 0.0), all.max - vec2(0.0, 4.0));
            ui.scope_builder(UiBuilder::new().max_rect(beside).layout(Layout::bottom_up(Align::Min)), words).inner
        } else { words(ui) };
        ui.add_space(12.0);
        act
    }

    fn shelf(&self, ui: &mut Ui, shelf: &Shelf, id: (u64, usize), whole: bool, share: bool) -> Option<Act> {
        let mut act = None;
        let wide = ui.available_width();
        let plain = shelf.items.iter().all(|i| i.thumb.is_none()); // moods and genres have no picture
        // how many fit on one page of this shelf
        let (columns, rows) = match shelf.kind {
            Kind::List => (if share && wide >= 760.0 && shelf.items.len() > 2 { 2 } else { 1 }, usize::MAX),
            Kind::Mix => (((wide / 380.0) as usize).clamp(1, 3), 4),
            Kind::Cards | Kind::Grid => (((wide + 16.0) / 172.0).floor().max(1.0) as usize, if shelf.kind == Kind::Grid { usize::MAX } else if plain { 3 } else { 1 }),
        };
        let fit = columns.saturating_mul(rows);
        let pages = shelf.items.len().div_ceil(fit);
        let key = ui.scope_id().with(id);
        let mut at = ui.data(|d| d.get_temp(key).unwrap_or(0_usize)).min(pages.saturating_sub(1));
        let songs = || shelf.items.iter().filter_map(Item::song).collect::<Vec<_>>();

        if !shelf.title.is_empty() {
            ui.add_space(22.0);
            let (rect, _) = ui.allocate_exact_size(vec2(wide, 38.0), Sense::hover());
            ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, rule()));
            line(ui, rect.left_center(), &shelf.title, bold(21.0), paper(), wide - if wide < 400.0 { 90.0 } else if shelf.more.is_some() { 290.0 } else { 200.0 });
            {
                // a child of its own: it must not move what comes below
                let ui = &mut ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
                ui.spacing_mut().item_spacing.x = 2.0;
                if pages > 1 {
                    if icon(ui, sign::RIGHT, "More", at + 1 < pages, false) { at += 1 }
                    if icon(ui, sign::LEFT, "Before", at > 0, false) { at -= 1 }
                    if wide >= 400.0 { ui.label(RichText::new(format!("{:02}/{pages:02}", at + 1)).monospace().size(12.0).color(dim())); ui.add_space(8.0); }
                }
                if shelf.kind == Kind::Mix && wide >= 400.0 && pill(ui, "Play all", false) { act = Some(Act::Play(songs(), 0)) }
                if let Some((id, params)) = &shelf.more && wide >= 400.0 && pill(ui, "See all", false) { act = Some(Act::Open(Place::Browse(id.clone(), params.clone()))) }
            }
            ui.data_mut(|d| d.insert_temp(key, at));
            ui.add_space(6.0);
        }

        let first = at.saturating_mul(fit).min(shelf.items.len());
        let shown = &shelf.items[first..shelf.items.len().min(first.saturating_add(fit))];
        let width = (wide + 16.0) / columns as f32 - 16.0;
        let across = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 16.0);
        let whole_light = ui.opacity();
        ui.multiply_opacity(appear(ui, key, at, 0.25));
        if matches!(shelf.kind, Kind::Cards | Kind::Grid) {
            for row in shown.chunks(columns) {
                ui.horizontal(|ui| for it in row {
                    if self.card(ui, it, width).clicked() { act = it.song().map(|s| Act::Play(vec![s], 0)).or_else(|| open(it)) }
                });
            }
        } else {
            // reads down, then across, like a tracklist
            let tall = shown.len().div_ceil(columns);
            for y in 0..tall {
                ui.horizontal(|ui| for x in 0..columns {
                    let Some(it) = shown.get(x * tall + y) else { continue };
                    let n = first + x * tall + y;
                    let song = it.song();
                    let sub = if whole { song.as_ref().map(|s| s.artist.as_str()).filter(|a| !a.is_empty()) } else { None }.unwrap_or(&it.subtitle);
                    let row = Row { number: (whole || shelf.kind == Kind::Mix).then_some(n + 1), title: &it.title, sub, thumb: it.thumb.as_deref(), round: it.round, now: song.as_ref().is_some_and(|s| self.is_now(s)), song: song.as_ref() };
                    if self.row(ui, width, row, &mut act) {
                        act = match &song {
                            Some(_) if whole => Some(Act::Play(songs(), shelf.items[..n].iter().filter(|i| i.song().is_some()).count())),
                            Some(s) => Some(Act::Play(vec![s.clone()], 0)),
                            None => open(it),
                        }
                    }
                });
            }
        }
        ui.set_opacity(whole_light);
        ui.spacing_mut().item_spacing.x = across;
        act
    }

    fn card(&self, ui: &mut Ui, it: &Item, width: f32) -> Response {
        let plain = it.thumb.is_none(); // moods and genres have no picture
        let (rect, r) = ui.allocate_exact_size(vec2(width, if plain { 48.0 } else { width + 48.0 }), Sense::click());
        let r = press(ui, r, &it.title);
        if !ui.is_rect_visible(rect) { return r }
        if plain {
            ui.painter().rect_filled(rect, 8.0, lift().lerp_to_gamma(hover(), hot(ui, &r, r.hovered())));
            line(ui, rect.left_center() + vec2(14.0, 0.0), &it.title, bold(14.0), paper(), width - 28.0);
            return r;
        }
        let cover = Rect::from_min_size(rect.min, vec2(width, width));
        self.art.paint(ui, it.thumb.as_deref(), cover, it.round);
        let near = hot(ui, &r, r.hovered());
        if near > 0.0 { ui.painter().rect_filled(cover, if it.round { width / 2.0 } else { 4.0 }, Color32::from_black_alpha((70.0 * near) as u8)); }
        if near > 0.0 && it.song().is_some() {
            let spot = cover.right_bottom() - vec2(30.0, 30.0 - 6.0 * (1.0 - near));
            ui.painter().circle_filled(spot, 20.0, Color32::from_white_alpha((255.0 * near) as u8));
            draw(ui, spot, sign::PLAY, 18.0, Color32::from_black_alpha((255.0 * near) as u8));
        }
        line(ui, cover.left_bottom() + vec2(0.0, 15.0), &it.title, bold(14.0), paper(), width);
        line(ui, cover.left_bottom() + vec2(0.0, 34.0), &it.subtitle, body(13.0), dim(), width);
        r
    }

    /// What a search most likely meant, large.
    fn top_result(&self, ui: &mut Ui, it: &Item) -> Option<Act> {
        ui.add_space(10.0);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width().min(620.0), 128.0), Sense::click());
        let r = press(ui, r, &format!("Top result: {}, {}", it.title, it.subtitle));
        let near = hot(ui, &r, r.hovered());
        ui.painter().rect_filled(rect, 10.0, lift().lerp_to_gamma(hover(), near));
        self.art.paint(ui, it.thumb.as_deref(), Rect::from_center_size(rect.left_center() + vec2(64.0, 0.0), vec2(96.0, 96.0)), it.round);
        let (at, song) = (rect.left_center() + vec2(132.0, 0.0), it.song());
        let room = rect.width() - 132.0 - if song.is_some() { 84.0 } else { 20.0 };
        line(ui, at - vec2(0.0, 32.0), "Top result", body(12.0), dim(), room);
        line(ui, at - vec2(0.0, 6.0), &it.title, bold(24.0), paper(), room);
        line(ui, at + vec2(0.0, 22.0), &it.subtitle, body(14.0), dim(), room);
        if song.is_some() {
            let spot = rect.right_center() - vec2(46.0, 0.0);
            ui.painter().circle_filled(spot, 22.0 + near, paper());
            draw(ui, spot, sign::PLAY, 20.0, ink());
        }
        if r.clicked() { song.map(|s| Act::Play(vec![s], 0)).or_else(|| open(it)) } else { None }
    }

    /// A song (or a place) on one line. True when it's clicked; its menu answers through `act`.
    fn row(&self, ui: &mut Ui, width: f32, row: Row, act: &mut Option<Act>) -> bool {
        ui.spacing_mut().item_spacing.y = 2.0;
        let (rect, r) = ui.allocate_exact_size(vec2(width, 56.0), Sense::click());
        ui.spacing_mut().item_spacing.y = 8.0;
        let r = press(ui, r, &format!("{}, {}", row.title, row.sub));
        if !ui.is_rect_visible(rect) { return r.clicked() }
        let hot = r.contains_pointer();
        let (near, lit) = (glide(ui.ctx(), r.id.with("hot"), hot, 0.15), glide(ui.ctx(), r.id.with("lit"), row.now, 0.25));
        if near.max(lit) > 0.0 { ui.painter().rect_filled(rect, 6.0, lift().lerp_to_gamma(hover(), lit).gamma_multiply(near.max(lit))); }
        let mut x = 8.0;
        if let Some(n) = row.number {
            let at = rect.left_center() + vec2(22.0, 0.0);
            if hot && row.song.is_some() { draw(ui, at, sign::PLAY, 15.0, paper()) }
            else { ui.painter().text(at, Align2::CENTER_CENTER, format!("{n:02}"), FontId::monospace(13.0), if row.now { paper() } else { dim() }); }
            x = 44.0;
        }
        self.art.paint(ui, row.thumb, Rect::from_center_size(rect.left_center() + vec2(x + 21.0, 0.0), vec2(42.0, 42.0)), row.round);
        let (at, room) = (rect.left_center() + vec2(x + 56.0, 0.0), rect.width() - x - 66.0 - if row.song.is_some() { 34.0 } else { 0.0 });
        line(ui, at - vec2(0.0, if row.sub.is_empty() { 0.0 } else { 9.0 }), row.title, bold(15.0), paper(), room);
        line(ui, at + vec2(0.0, 11.0), row.sub, body(13.0), dim(), room);
        if let Some(song) = row.song {
            let spot = Rect::from_center_size(rect.right_center() - vec2(22.0, 0.0), vec2(34.0, 34.0));
            let more = press(ui, ui.interact(spot, r.id.with("more"), Sense::click()), &format!("More for {}", row.title));
            draw(ui, spot.center(), sign::MORE, 20.0, if more.hovered() { paper() } else { dim() });
            let mut menu = |ui: &mut Ui| {
                if menu_item(ui, "Play next", false) { *act = Some(Act::Next(song.clone())) }
                if menu_item(ui, "Add to queue", false) { *act = Some(Act::Queue(song.clone())) }
                if self.saved.download(&song.id).is_some() { if menu_item(ui, "Remove download", false) { *act = Some(Act::Delete(song.id.clone())) } }
                else if menu_item(ui, "Download", false) { *act = Some(Act::Download(vec![song.clone()])) }
            };
            Popup::menu(&more).show(&mut menu);
            r.context_menu(&mut menu);
        }
        r.clicked()
    }

    /// Room for Google's page, with a way out above it.
    fn sign_in_page(&mut self, ui: &mut Ui) {
        ui.painter().rect_filled(ui.max_rect(), 0.0, ink());
        let area = web_area(ui);
        if let Some(w) = &mut self.web { w.place(area) }
        let top = Rect::from_min_size(ui.max_rect().min + vec2(18.0, 12.0), vec2(ui.max_rect().width() - BUTTONS - 18.0, 34.0));
        ui.scope_builder(UiBuilder::new().max_rect(top).layout(Layout::left_to_right(Align::Center)), |ui| {
            if pill(ui, "Cancel", false) || ui.input(|i| i.key_pressed(Key::Escape)) { self.web = None }
            ui.label(RichText::new("This is Google's own page. Kasic never sees your password.").size(13.0).color(dim()));
        });
    }

    fn together_panel(&mut self, ui: &mut Ui) {
        use session::Role::*;
        if panel_title(ui, "Listen together") { self.side = None }
        ScrollArea::vertical().id_salt("together").auto_shrink(false).show(ui, |ui| {
            let small = |ui: &mut Ui, text: &str| { ui.label(RichText::new(text).size(13.0).color(dim())); };
            let heading = |ui: &mut Ui, text: &str| { ui.add_space(12.0); ui.label(RichText::new(text).font(bold(14.0))); };
            let field = |ui: &mut Ui, text: &mut String, hint: &str| ui.add(TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY).margin(Margin::symmetric(14, 9)));
            let live = self.session.code.is_some();
            small(ui, match self.session.role {
                None => "Hear the same song at the same moment as your friends, on PC or phone. Everyone plays the music themselves, so it sounds as good as on your own.",
                Some(Host) if self.session.guests.is_empty() => "You're hosting. Share the link to bring friends in.",
                Some(Host) => "You're hosting. What you play, they hear.",
                Some(Guest) if self.session.waiting_room => "Waiting for the host to let you in…",
                Some(Guest) if live => "You're listening along. Songs you pick go to the host's queue, and the host controls play and pause. You can still pause here.",
                Some(Guest) => "",
            });
            if let Some(s) = &self.session.status { ui.add_space(6.0); ui.label(s); }
            ui.add_space(8.0);
            match self.session.role {
                None => {
                    if pill(ui, "Start a session", true) { self.session.host(self.saved.approve, self.wake()) }
                    heading(ui, "Got an invite?");
                    field(ui, &mut self.invite, "Paste the invite link");
                    let token = session::invite(&self.invite);
                    if let Some(t) = token.clone().filter(|t| *t != self.peeked) {
                        self.peeked = t.clone();
                        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                        std::thread::spawn(move || if session::over(&t) { let _ = tx.send(crate::Msg::Ended(t)); ctx.request_repaint() });
                    }
                    let ended = token.as_ref().is_some_and(|t| self.session.is_ended(t));
                    if ended { small(ui, "This invite has expired: the session has ended. Ask for a new one.") }
                    else if token.is_none() && !self.invite.trim().is_empty() { small(ui, "That doesn't look like a Kasic invite.") }
                    let Some(token) = token.filter(|_| !ended) else { return };
                    heading(ui, "Join as");
                    if field(ui, &mut self.saved.name, "Your name").changed() { self.saved.name = self.saved.name.chars().take(40).collect(); self.keep() }
                    small(ui, "The host sees this name before letting you in.");
                    ui.add_enabled_ui(!self.saved.name.trim().is_empty(), |ui| if pill(ui, "Join", true) { self.session.join(&token, self.saved.name.trim(), self.wake()) });
                }
                Some(Host) => {
                    if let Some(link) = self.session.link() {
                        ui.label(RichText::new(&link).monospace().size(12.0));
                        if pill(ui, "Copy invite link", true) { ui.copy_text(link); self.tell("Link copied") }
                        ui.add_space(6.0);
                        let mut approve = self.session.approve;
                        if ui.checkbox(&mut approve, "Ask before letting people in").changed() { self.session.set_approve(approve); self.saved.approve = approve; self.keep() }
                        small(ui, if approve { "You choose who joins, even if the link gets around." } else { "Anyone with the link joins right away." });
                    }
                    // while the connection is away, these would go nowhere
                    ui.scope(|ui| {
                    if self.session.status.is_some() { ui.disable() }
                    if !self.session.waiting.is_empty() { heading(ui, "Wants to join") }
                    for p in &self.session.waiting {
                        ui.add(egui::Label::new(&p.name).truncate());
                        ui.horizontal(|ui| {
                            if pill(ui, "Let in", true) { self.session.admit(p.id, true) }
                            if pill(ui, "Decline", false) { self.session.admit(p.id, false) }
                        });
                    }
                    if !self.session.guests.is_empty() { heading(ui, &format!("Listening: {}", self.session.guests.len())) }
                    for p in self.session.guests.clone() {
                        ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if pill(ui, "Remove", false) { self.session.remove(p.id) }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(&p.name).truncate()));
                        }));
                    }
                    });
                    ui.add_space(12.0);
                    if pill(ui, "End session", false) { self.session.leave() }
                }
                Some(Guest) => if pill(ui, if live { "Leave" } else { "Cancel" }, false) { self.session.leave() },
            }
        });
    }

    /// A short message above the player bar, gone after a few seconds.
    fn toast(&mut self, ui: &Ui) {
        const STAY: f32 = 4.0;
        self.notice.take_if(|(_, at)| at.elapsed().as_secs_f32() > STAY);
        let Some((text, at)) = &self.notice else { return };
        let age = at.elapsed().as_secs_f32();
        let near = if pace(1.0) == 0.0 { 1.0 } else { egui::emath::easing::cubic_out((age / 0.25).min((STAY - age) / 0.25).clamp(0.0, 1.0)) };
        if near < 1.0 { ui.ctx().request_repaint() } else { ui.ctx().request_repaint_after(Duration::from_secs_f32((STAY - 0.25 - age).max(0.01))) }
        let all = ui.max_rect();
        let mut painter = ui.painter().clone().with_layer_id(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("toast"))); // over the settings too
        painter.multiply_opacity(near);
        let galley = one_line(ui, text, body(14.0), ink(), all.width() - 80.0);
        let rect = Rect::from_center_size(pos2(all.center().x, all.bottom() - 112.0 + 10.0 * (1.0 - near)), galley.size() + vec2(32.0, 18.0));
        painter.rect_filled(rect, rect.height() / 2.0, paper());
        painter.galley(rect.min + vec2(16.0, 9.0), galley, ink());
        ui.interact(rect, ui.scope_id().with("toast"), Sense::hover()).widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    }

    fn is_now(&self, s: &Song) -> bool { self.queue.get(self.at).is_some_and(|q| q.id == s.id) }

    fn queue_list(&mut self, ui: &mut Ui) -> Option<Act> {
        let (mut act, mut menu) = (None, None);
        if panel_title(ui, "Queue") { self.side = None }
        // played songs leave the list; Back still finds them
        ScrollArea::vertical().id_salt("queue").auto_shrink(false).show(ui, |ui| for (i, s) in self.queue.iter().enumerate().skip(self.at) {
            let row = Row { number: Some(i - self.at + 1), title: &s.title, sub: &s.artist, thumb: s.thumb.as_deref(), round: false, now: i == self.at, song: None };
            if self.row(ui, ui.available_width(), row, &mut menu) { act = Some(Act::Jump(i)) }
        });
        act
    }

    /// The cover's colours behind everything; another song's fade in over the last one's, once they're here.
    fn scene(&self, ui: &mut Ui, deep: f32) {
        let id = ui.scope_id().with("scene");
        let next = self.queue[self.at].thumb.clone();
        let (mut last, mut now) = ui.data(|d| d.get_temp::<(Option<String>, Option<String>)>(id)).unwrap_or_default();
        if now != next && next.as_deref().is_none_or(|u| self.art.blurred(u).is_some()) {
            (last, now) = (now, next);
            ui.data_mut(|d| d.insert_temp(id, (last.clone(), now.clone())));
        }
        let near = appear(ui, "scene", &now, 0.8);
        for (url, light) in [(last.filter(|_| near < 1.0), deep), (now, deep * near)] {
            let mut ui = ui.new_child(UiBuilder::new());
            ui.multiply_opacity(light);
            if let Some(u) = url { self.art.backdrop(&ui, &u, ui.max_rect()) }
        }
    }

    /// The whole window for the song: its cover on the left, big lyrics on the right.
    fn stage(&mut self, ui: &mut Ui) -> Option<Act> {
        let mut act = None;
        let song = self.queue[self.at].clone();
        let all = ui.max_rect();
        let steady = ui.opacity();
        ui.multiply_opacity(appear(ui, "song", self.song_id, 0.5));
        // room for the switches, and for the chords
        let (over, under) = (20.0, if self.saved.chords { 130.0 } else { 0.0 });
        let side = (all.width() * 0.33).min(all.height() - 150.0 - over - under).max(120.0);
        let cover = Rect::from_center_size(pos2(all.left() + all.width() * 0.222, all.center().y - 32.0 + (over - under) / 2.0), vec2(side, side));
        self.art.paint(ui, song.thumb.as_deref(), cover, false);
        for (y, text, font, color) in [(36.0, &song.title, bold(24.0), paper()), (66.0, &song.artist, body(16.0), Color32::from_white_alpha(190))] {
            let galley = one_line(ui, text, font, color, side);
            ui.painter().galley(cover.center_bottom() + vec2(-galley.size().x / 2.0, y - galley.size().y / 2.0), galley, color);
        }
        // as they sound in the key that's chosen
        let key = self.saved.tune.key;
        let chords: Option<Vec<_>> = self.chords.as_ref().filter(|_| self.saved.chords).map(|c| c.iter().map(|(at, c)| (*at, c.map(|c| moved(c, key)))).collect());
        let chords = chords.as_deref();
        if self.saved.chords { chord_strip(ui, cover.center_bottom() + vec2(0.0, 92.0), chords, self.player.position()) }
        ui.set_opacity(steady);
        let corner = Rect::from_min_size(all.min + vec2(12.0, 10.0), vec2(34.0, 34.0));
        if ui.scope_builder(UiBuilder::new().max_rect(corner), |ui| icon(ui, sign::DOWN, "Close the lyrics", true, false)).inner { self.side = None }
        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_size(corner.right_top() + vec2(6.0, 2.0), vec2(all.width() - 58.0 - BUTTONS, 30.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            let mut sound = false;
            let (got, preparing) = (crate::karaoke::GOT.load(std::sync::atomic::Ordering::Relaxed), self.player.preparing());
            if preparing { ui.ctx().request_repaint_after(Duration::from_millis(250)) }
            for (i, (name, on)) in [("Romanize", &mut self.saved.romanize), ("Translate", &mut self.saved.translate), ("Karaoke", &mut self.saved.tune.karaoke), ("Chords", &mut self.saved.chords)].into_iter().enumerate() {
                let (fill, ink) = if *on { (Color32::from_white_alpha(225), Color32::BLACK) } else { (Color32::from_white_alpha(26), Color32::WHITE) };
                let r = ui.add(egui::Button::selectable(*on, RichText::new(if i == 2 && *on && got < 100 { format!("Karaoke {got}%") } else if i == 2 && preparing { "Karaoke…".into() } else { name.to_string() }).font(bold(13.0)).color(ink)).fill(fill)).on_hover_cursor(CursorIcon::PointingHand);
                if r.on_hover_text(["In Latin letters, made on this PC", "Sends the lyrics to Unison and Google Translate", "Takes the singer out, on this PC. The first time, it downloads 42 MB", "Chords above the lyrics, heard from the song on this PC"][i]).clicked() {
                    *on = !*on;
                    self.unsaved.get_or_insert_with(std::time::Instant::now);
                    match i {
                        2 => sound = true,
                        3 => {}
                        _ => { self.extra_pressed = *on; if self.extras[i].is_none() { self.extras_for[i] = 0 } } // ask again if it failed before
                    }
                }
            }
            if sound { act = Some(Act::Sing) }
            // easier to sing, or to play: with the chords
            let mut to = key;
            // one pill with three buttons
            egui::Frame::new().fill(Color32::from_white_alpha(26)).corner_radius(15.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let part = |ui: &mut Ui, text: &str, on: bool, hint: &str| {
                    let (fill, ink) = if on { (Color32::from_white_alpha(225), Color32::BLACK) } else { (Color32::TRANSPARENT, Color32::WHITE) };
                    ui.add(egui::Button::new(RichText::new(text).font(bold(13.0)).color(ink)).fill(fill)).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked()
                };
                if part(ui, "−", false, "The song and its chords half a tone lower") { to = (key - 1).max(-6) }
                if part(ui, &if key == 0 { "Key".into() } else { format!("Key {key:+}") }, key != 0, "Back to the song's own key") { to = 0 }
                if part(ui, "+", false, "The song and its chords half a tone higher") { to = (key + 1).min(6) }
            });
            if to != key { self.saved.tune.key = to; self.player.tune.set(self.saved.tune) }
        });

        let words = Rect::from_min_max(pos2(all.left() + all.width() * 0.445, all.top() + 52.0), pos2(all.right() - all.width() * 0.045, all.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(words), |ui| {
            ui.multiply_opacity(appear(ui, "words", (self.song_id, self.lyrics.is_some()), 0.5));
            let quiet = |ui: &mut Ui, text: &str| ui.painter().text(words.left_center(), Align2::LEFT_CENTER, text, bold(20.0), Color32::from_white_alpha(170));
            let found = match &self.lyrics {
                None => { quiet(ui, "Looking for lyrics…"); return }
                Some(None) => { quiet(ui, "No lyrics found for this song."); return }
                Some(Some(l)) => l,
            };
            let (timed, at) = (found.synced(), self.player.position());
            let now = found.lines.iter().rposition(|l| l.at.is_some_and(|t| t <= at));
            let extras = [(self.saved.romanize, &self.extras[0]), (self.saved.translate, &self.extras[1])].map(|(on, e)| e.as_ref().filter(|_| on));
            let shape = (all.size() * self.saved.lyric_size, extras.map(|e| e.is_some()), chords.is_some());
            // a new size moves every line, so find the current one again
            let resized = ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or(ui.scope_id().with("size"), shape), shape) != shape);
            let moved = now != self.lyric_line || resized;
            let size = (all.height() * 0.04).clamp(20.0, 38.0) * if timed { 1.0 } else { 0.75 } * self.saved.lyric_size;
            // sharp while the mouse is over them, to read back and click
            let reading = ui.rect_contains_pointer(words);
            ui.spacing_mut().scroll.fade.strength = 0.0;
            ui.style_mut().scroll_animation = egui::style::ScrollAnimation::duration(0.5);
            ScrollArea::vertical().id_salt(("lyrics", self.song_id)).auto_shrink(false).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = size * if timed { 1.15 } else { 0.4 };
                // room above and below, so the first and last lines reach the singing height too
                ui.add_space(if timed { all.height() * 0.38 } else { 48.0 });
                for (i, l) in found.lines.iter().enumerate() {
                    let text = if l.text.trim().is_empty() { "♪" } else { &l.text };
                    let mut job = LayoutJob::simple(text.into(), bold(size), Color32::PLACEHOLDER, ui.available_width());
                    job.wrap.break_anywhere = false;
                    // the chords stand above each row
                    let sharp = timed && chords.is_some();
                    if sharp { job.sections[0].format.line_height = Some(size * 2.0) }
                    let galley = ui.painter().layout_job(job);
                    let more: Vec<_> = extras.iter().flatten().filter_map(|e| e.get(i).filter(|l| !l.text.is_empty()))
                        .map(|l| (l, ui.painter().layout(l.text.clone(), body(size * 0.55), Color32::PLACEHOLDER, ui.available_width()))).collect();
                    let tall = galley.size().y + more.iter().map(|(_, g)| g.size().y + 4.0).sum::<f32>();
                    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), tall), if timed { Sense::click() } else { Sense::hover() });
                    // the line being sung sits a little above the middle
                    if now == Some(i) && moved { ui.scroll_to_rect(rect.translate(vec2(0.0, all.height() * 0.09)), Some(Align::Center)) }
                    let r = if timed { press(ui, r, text) } else { r };
                    if let (Some(to), true) = (l.at, r.clicked()) { act = Some(Act::Seek(to)) }

                    let past = now.map_or(0, |n| n.saturating_sub(i));
                    let light = if !timed { 235.0 } else if r.hovered() { 200.0 } else if past > 0 && !reading { [55.0, 40.0, 28.0][past.min(3) - 1] } else { 75.0 };
                    let blur = if past > 0 && !reading && self.saved.lyric_blur { size * [0.05, 0.075, 0.1][past.min(3) - 1] } else { 0.0 };
                    let glide = |what: &str, to: f32| ui.ctx().animate_value_with_time(ui.scope_id().with((what, i)), to, 0.4);
                    // 1 while the line is sung, fading away after
                    let (light, blur, lit) = (glide("light", light), glide("blur", blur), glide("lit", if now == Some(i) { 1.0 } else { 0.0 }));
                    if !ui.is_rect_visible(rect) { continue }
                    soft(ui.painter(), rect.min, &galley, light, blur);
                    if let (Some(chords), Some(start), true) = (chords, l.at, sharp) {
                        let end = found.lines.get(i + 1).and_then(|l| l.at).unwrap_or(self.length).max(start);
                        chords_over(ui.painter(), rect.min, &galley, text, l, end, chords, size, light + (255.0 - light) * lit);
                    }
                    let mut under = rect.min + vec2(0.0, galley.size().y + 4.0);
                    for (l, g) in &more {
                        // word by word where the timing is known, else the whole line
                        let whole = if l.words.is_empty() { lit } else { 0.0 };
                        soft(ui.painter(), under, g, light + (200.0 - light).max(0.0) * whole, blur);
                        if whole == 0.0 && lit > 0.0 { sing(ui, under, g, &l.text, l.sung(at), lit) }
                        under.y += g.size().y + 4.0;
                    }
                    if lit == 0.0 { continue }
                    let (from, to, part) = if l.text.trim().is_empty() { (text.len(), text.len(), 1.0) } else { l.sung(at) };
                    sing(ui, rect.min, &galley, text, (from, to, part), lit);
                }
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| for (text, url) in &found.credit {
                    ui.hyperlink_to(RichText::new(text).size(13.0).color(Color32::from_white_alpha(170)), url);
                });
                ui.add_space(if timed { all.height() * 0.5 } else { 48.0 });
            });
            // words fill in smoothly
            if self.player.playing() && now.is_some_and(|n| !found.lines[n].words.is_empty()) { ui.ctx().request_repaint_after(Duration::from_millis(16)) }
            self.lyric_line = now;
        });
        act
    }

    fn bar(&mut self, ui: &mut Ui) -> Option<Act> {
        let mut act = None;
        let song = self.queue[self.at].clone();
        let all = ui.max_rect();
        let length = self.length.as_secs_f32();
        let mut at = self.drag.unwrap_or(self.player.position().as_secs_f32()).min(length);

        // the song's line runs along the top edge of the bar
        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_size(all.min, vec2(all.width(), 14.0))), |ui| {
            ui.spacing_mut().interact_size.y = 14.0;
            let r = slider(ui, &mut at, length.max(1.0), all.width(), self.player.loaded());
            r.widget_info(|| WidgetInfo::slider(true, at as f64, "Position in the song"));
            if r.dragged() { self.drag = Some(at) }
            else if r.drag_stopped() || r.changed() { self.drag = None; act = Some(Act::Seek(Duration::from_secs_f32(at))) }
        });

        let area = Rect::from_min_max(all.min + vec2(16.0, 14.0), all.max - vec2(16.0, 4.0));
        let wing = (area.width() - 220.0) / 2.0;
        let left = Rect::from_min_size(area.min, vec2(wing, area.height()));
        self.art.paint(ui, song.thumb.as_deref(), Rect::from_center_size(left.left_center() + vec2(25.0, 0.0), vec2(50.0, 50.0)), false);
        let dim = if self.side == Some(Side::Lyrics) { Color32::from_white_alpha(185) } else { dim() };
        let (sub, color) = match &self.error { Some(e) => (e, paper()), None => (&song.artist, dim) };
        line(ui, left.left_center() + vec2(64.0, -10.0), &song.title, bold(15.0), paper(), wing - 146.0);
        line(ui, left.left_center() + vec2(64.0, 11.0), sub, body(13.0), color, wing - 146.0);
        // like and download stay beside the name, however wide the window is
        let named = one_line(ui, &song.title, bold(15.0), paper(), wing - 146.0).size().x.max(one_line(ui, sub, body(13.0), color, wing - 146.0).size().x);
        ui.interact(left, ui.scope_id().with("now"), Sense::hover()).on_hover_text(format!("{}\n{sub}", song.title));

        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_size(pos2(left.left() + 64.0 + named + 10.0, left.top()), vec2(68.0, left.height()))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let liked = self.saved.likes.contains(&song.id);
            if icon(ui, if liked { sign::HEART_FILL } else { sign::HEART }, if liked { "Unlike" } else { "Like" }, true, false) { act = Some(Act::Like) }
            let (saved, coming) = (self.saved.download(&song.id).is_some(), self.saved.getting.iter().any(|s| s.id == song.id));
            if icon(ui, sign::DOWNLOAD, if saved { "Remove download" } else if coming { "Downloading…" } else { "Download" }, !coming, saved) {
                act = Some(if saved { Act::Delete(song.id.clone()) } else { Act::Download(vec![song.clone()]) });
            }
        });

        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_center_size(area.center(), vec2(212.0, area.height()))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if icon(ui, sign::SHUFFLE, "Shuffle what's next", self.at + 1 < self.queue.len(), false) { act = Some(Act::Shuffle) }
            if icon(ui, sign::PREVIOUS, "Previous", true, false) { act = Some(Act::Back) }
            let (rect, r) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
            if self.loading || self.player.waiting() { egui::Spinner::new().paint_at(ui, rect.shrink(9.0)) } else {
                let playing = self.player.playing();
                let r = press(ui, r, if playing { "Pause" } else { "Play" });
                ui.painter().circle_filled(rect.center(), 22.0, paper().lerp_to_gamma(tone(215, 50), hot(ui, &r, r.hovered())));
                draw(ui, rect.center(), if playing { sign::PAUSE } else { sign::PLAY }, 20.0, ink());
                if r.clicked() { act = Some(Act::Toggle) }
            }
            if icon(ui, sign::NEXT, "Next", self.at + 1 < self.queue.len(), false) { act = Some(Act::Skip) }
            if icon(ui, if self.repeat { sign::REPEAT_ONE } else { sign::REPEAT }, "Repeat this song", true, self.repeat) { self.repeat = !self.repeat }
        });

        let right = Rect::from_min_max(pos2(area.right() - wing, area.top()), area.max);
        ui.scope_builder(UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (sign, name, side) in [(sign::QUEUE, "Queue", Side::Queue), (sign::LYRICS, "Lyrics", Side::Lyrics)] {
                let on = self.side == Some(side);
                if icon(ui, sign, name, true, on) { self.side = (!on).then_some(side); self.lyric_line = None }
            }
            ui.add_space(6.0);
            let r = slider(ui, &mut self.saved.volume, 1.0, 76.0, true);
            r.widget_info(|| WidgetInfo::slider(true, self.saved.volume as f64, "Volume"));
            if r.changed() { self.muted = None; self.player.set_volume(self.saved.volume); self.keep() }
            let quiet = self.saved.volume == 0.0;
            if icon(ui, if quiet { sign::MUTED } else { sign::SOUND }, if quiet { "Sound on" } else { "Mute" }, true, false) {
                self.saved.volume = if quiet { self.muted.take().unwrap_or(0.8) } else { self.muted = Some(self.saved.volume); 0.0 };
                self.player.set_volume(self.saved.volume);
                self.keep();
            }
            ui.add_space(6.0);
            if wing >= 310.0 { ui.label(RichText::new(format!("{} / {}", time(at), time(length))).monospace().size(12.0).color(dim)); }
        });
        act
    }
}

fn slider(ui: &mut Ui, value: &mut f32, max: f32, width: f32, enabled: bool) -> Response {
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = width;
        let v = ui.visuals_mut();
        v.selection.bg_fill = paper();
        // the filled part reaches past the handle by the corner size
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] { w.corner_radius = CornerRadius::same(1) }
        // the handle shows once the mouse or the keyboard is on it
        v.widgets.inactive.expansion = -20.0;
        v.widgets.inactive.fg_stroke = Stroke::NONE;
        let mut r = ui.add_enabled(enabled, Slider::new(value, 0.0..=max).show_value(false).trailing_fill(true).handle_shape(egui::style::HandleShape::Circle));
        // egui's slider only follows drags, and misses a tap that comes and goes within one frame
        let tap = ui.interact(r.rect, r.id.with("tap"), if enabled { Sense::CLICK } else { Sense::hover() });
        if let (true, Some(at)) = (tap.clicked(), tap.interact_pointer_pos()) {
            *value = ((at.x - r.rect.left()) / r.rect.width()).clamp(0.0, 1.0) * max;
            r.mark_changed();
        }
        r
    }).inner
}

/// The width of the queue and of Listen together.
const PANEL: f32 = 320.0;

/// Room the window's three buttons take at the top right.
const BUTTONS: f32 = 138.0;

/// A strip along the top that moves the window, like a title bar. Over the lyrics it starts after their switches.
fn grip(ui: &Ui, id: &str, height: f32) {
    let all = ui.ctx().content_rect();
    let strip = Rect::from_min_max(all.min + vec2(if height < 40.0 { 620.0 } else { 0.0 }, 0.0), pos2(all.right(), all.top() + height));
    let r = ui.interact(strip, ui.scope_id().with(id), Sense::CLICK | Sense::DRAG);
    if r.double_clicked() { ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized(ui))) }
    else if r.drag_started_by(egui::PointerButton::Primary) { ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag) }
}

fn maximized(ui: &Ui) -> bool { ui.input(|i| i.viewport().maximized.unwrap_or(false)) }

/// What Windows' own frame would give: minimize, maximize, close, and edges to resize by.
fn frame(ui: &Ui) {
    let (all, big) = (ui.ctx().content_rect(), maximized(ui));
    let commands = [("Minimize", ViewportCommand::Minimized(true)), (if big { "Restore" } else { "Maximize" }, ViewportCommand::Maximized(!big)), ("Close", ViewportCommand::Close)];
    for (i, (name, command)) in commands.into_iter().enumerate() {
        let rect = Rect::from_min_size(pos2(all.right() - BUTTONS + 46.0 * i as f32, all.top()), vec2(46.0, 32.0));
        let r = ui.interact(rect, ui.scope_id().with(("window button", i)), Sense::CLICK);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        let (p, c, line) = (ui.painter(), rect.center().round() + vec2(0.5, 0.5), Stroke::new(1.0, paper()));
        if r.hovered() { p.rect_filled(rect, 0.0, if i == 2 { Color32::from_rgb(196, 43, 28) } else { veil(28) }); }
        match i {
            0 => { p.hline(c.x - 5.0..=c.x + 5.0, c.y, line); }
            1 if big => {
                p.rect_stroke(Rect::from_center_size(c + vec2(-1.0, 1.0), vec2(8.0, 8.0)), 1.0, line, egui::StrokeKind::Middle);
                p.line_segment([c + vec2(-3.0, -5.0), c + vec2(5.0, -5.0)], line);
                p.line_segment([c + vec2(5.0, -5.0), c + vec2(5.0, 3.0)], line);
            }
            1 => { p.rect_stroke(Rect::from_center_size(c, vec2(10.0, 10.0)), 1.0, line, egui::StrokeKind::Middle); }
            _ => for dir in [1.0, -1.0] { p.line_segment([c + vec2(-5.0, -5.0 * dir), c + vec2(5.0, 5.0 * dir)], line); },
        }
        if r.clicked() { ui.ctx().send_viewport_cmd(command) }
    }
    if big { return }
    use egui::ResizeDirection::*;
    let (e, corner) = (4.0, 10.0);
    let (l, r, t, b) = (all.left(), all.right(), all.top(), all.bottom());
    let edges = [
        (North, CursorIcon::ResizeVertical, [l, t, r, t + e]), (South, CursorIcon::ResizeVertical, [l, b - e, r, b]),
        (West, CursorIcon::ResizeHorizontal, [l, t, l + e, b]), (East, CursorIcon::ResizeHorizontal, [r - e, t, r, b]),
        // corners last: they win over the edges
        (NorthWest, CursorIcon::ResizeNwSe, [l, t, l + corner, t + corner]), (SouthEast, CursorIcon::ResizeNwSe, [r - corner, b - corner, r, b]),
        (NorthEast, CursorIcon::ResizeNeSw, [r - e, t, r, t + corner]), (SouthWest, CursorIcon::ResizeNeSw, [l, b - corner, l + corner, b]),
    ];
    for (i, (way, cursor, [x0, y0, x1, y1])) in edges.into_iter().enumerate() {
        let edge = ui.interact(Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), ui.scope_id().with(("edge", i)), Sense::DRAG).on_hover_cursor(cursor);
        if edge.drag_started_by(egui::PointerButton::Primary) { ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(way)) }
    }
}

/// Where Google's sign-in page goes: below the top strip, leaving the edges to resize by.
pub fn web_area(ui: &Ui) -> Rect {
    let all = ui.ctx().content_rect();
    // the page is placed in Windows' points, which don't know this app's own zoom
    Rect::from_min_max(all.min + vec2(5.0, 58.0), all.max - vec2(5.0, 5.0)) * ui.ctx().zoom_factor()
}

/// A line of the menu on the left.
fn nav(ui: &mut Ui, name: &str, sign: char, on: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let r = press(ui, r, name);
    let (near, lit) = (hot(ui, &r, on || r.hovered()), glide(ui.ctx(), r.id.with("lit"), on, 0.25));
    let color = dim().lerp_to_gamma(paper(), near);
    if near > 0.0 { ui.painter().rect_filled(rect, 10.0, lift().lerp_to_gamma(hover(), lit).gamma_multiply(near)); }
    draw(ui, rect.left_center() + vec2(22.0, 0.0), sign, 20.0, color);
    if rect.width() < 120.0 { return r.on_hover_text(name) }
    line(ui, rect.left_center() + vec2(42.0, 0.0), name, if on { bold(15.0) } else { body(15.0) }, color, rect.width() - 46.0);
    r
}

/// A side panel's name, and the way to close it. True when it's to close.
fn panel_title(ui: &mut Ui, name: &str) -> bool {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 34.0), Layout::left_to_right(Align::Center), |ui| {
        ui.label(RichText::new(name).font(bold(20.0)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| icon(ui, sign::RIGHT, "Close this panel", true, false)).inner
    }).inner
}

/// The top of the library: the account's own lists, or what signing in brings.
fn library(ui: &mut Ui, saved: usize) -> Option<Act> {
    let mut act = None;
    ui.label(RichText::new("Library").font(bold(32.0)));
    ui.add_space(8.0);
    let page = |id: &str| Act::Open(Place::Browse(id.into(), None));
    let downloads = match saved { 0 => "Play without internet".into(), 1 => "1 song".into(), n => format!("{n} songs") };
    let kept = ("Downloads", downloads, sign::DOWNLOAD, Act::Open(Place::Downloads));
    let tiles = if account::signed_in() {
        vec![("Liked songs", "From your account".into(), sign::HEART_FILL, page("VLLM")), ("History", "What you played".into(), sign::HISTORY, page("FEmusic_history")), kept]
    } else {
        vec![("Sign in with Google", "For your likes, playlists and history".into(), sign::PERSON, Act::SignIn), kept]
    };
    let columns = ((ui.available_width() / 250.0) as usize).clamp(1, 3);
    let width = ((ui.available_width() + 12.0) / columns as f32 - 12.0).min(380.0);
    let mut tiles = tiles.into_iter().peekable();
    while tiles.peek().is_some() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for (name, about, sign, what) in tiles.by_ref().take(columns) {
                let (rect, r) = ui.allocate_exact_size(vec2(width, 76.0), Sense::click());
                let r = press(ui, r, &format!("{name}, {about}"));
                ui.painter().rect_filled(rect, 10.0, lift().lerp_to_gamma(hover(), hot(ui, &r, r.hovered())));
                let badge = Rect::from_center_size(rect.left_center() + vec2(38.0, 0.0), vec2(48.0, 48.0));
                ui.painter().rect_filled(badge, 8.0, rule());
                draw(ui, badge.center(), sign, 22.0, paper());
                line(ui, rect.left_center() + vec2(76.0, -10.0), name, bold(15.0), paper(), width - 88.0);
                line(ui, rect.left_center() + vec2(76.0, 11.0), &about, body(13.0), dim(), width - 88.0);
                if r.clicked() { act = Some(what) }
            }
        });
    }
    ui.add_space(12.0);
    act
}

/// Moods, side by side on as many lines as they need.
fn chips(ui: &mut Ui, chips: &[Chip]) -> Option<Act> {
    let mut act = None;
    ui.horizontal_wrapped(|ui| for c in chips {
        if pill(ui, &c.name, c.on) { act = Some(Act::Open(c.place.clone())) }
    });
    act
}

fn open(it: &Item) -> Option<Act> { it.browse.clone().map(|(id, params)| Act::Open(Place::Browse(id, params))) }
