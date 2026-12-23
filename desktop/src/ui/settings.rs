//! Settings: a sheet over the page, its categories down the side and the one picked beside them. The player bar stays in use below it.
use super::*;
use crate::{store, tune::{BANDS, MOST}};

#[derive(Clone, Copy, PartialEq, Hash, Default, Debug)]
pub enum Tab { #[default] Playback, Sound, Equalizer, Lyrics, Content, General, Downloads, Shortcuts, Advanced, About }
use Tab::*;

type Category = (Tab, &'static str, char);
const GROUPS: [(&str, &[Category]); 2] = [
    ("Listening", &[(Playback, "Playback", sign::PLAY_LINE), (Sound, "Sound", sign::SOUND), (Equalizer, "Equalizer", sign::SLIDERS), (Lyrics, "Lyrics", sign::LYRICS), (Content, "Content", sign::SHIELD)]),
    ("App", &[(General, "General", sign::GEAR), (Downloads, "Downloads", sign::DOWNLOAD), (Shortcuts, "Keyboard shortcuts", sign::KEYBOARD), (Advanced, "Advanced", sign::WRENCH), (About, "About", sign::INFO)]),
];

const PRESETS: [(&str, [f32; 10]); 8] = [
    ("Flat", [0.0; 10]),
    ("Bass boost", [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Treble boost", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0]),
    ("Vocal", [-2.0, -2.0, -1.0, 1.0, 3.0, 3.0, 2.0, 1.0, 0.0, -1.0]),
    ("Rock", [4.0, 3.0, 2.0, 0.0, -1.0, -1.0, 1.0, 2.0, 3.0, 4.0]),
    ("Pop", [-1.0, 0.0, 2.0, 3.0, 3.0, 2.0, 0.0, -1.0, -1.0, -1.0]),
    ("Electronic", [5.0, 4.0, 1.0, 0.0, -2.0, 1.0, 0.0, 1.0, 4.0, 5.0]),
    ("Acoustic", [3.0, 3.0, 2.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 1.0]),
];

const KEYS: [(&str, &str); 9] = [("Play or pause", "Space"), ("Previous song", "Ctrl + ←"), ("Next song", "Ctrl + →"), ("Search", "Ctrl + F"), ("Settings", "Ctrl + ,"),
    ("Back", "Alt + ←"), ("Forward", "Alt + →"), ("Reload the page", "F5"), ("Close the lyrics or settings", "Esc")];

const RELEASES: &str = "https://github.com/kayetsx/Kasic-Music-Player/releases/latest";
const SOURCE: &str = "https://github.com/kayetsx/Kasic-Music-Player";

#[derive(Default)]
pub struct Settings {
    pub open: bool,
    tab: Tab,
    find: String,
    /// the sound outputs Windows has
    pub outputs: Vec<String>,
    /// how many downloads there were when their size was added up, and that size
    size: (usize, u64),
    /// the button that was pressed once and waits for the second press
    sure: Option<&'static str>,
}

/// One card's rows. While searching, only those that match show.
struct Rows<'a> { find: &'a str, shown: usize }

impl Rows<'_> {
    fn fits(&self, words: &str) -> bool { let words = words.to_lowercase(); self.find.split_whitespace().all(|w| words.contains(&w.to_lowercase())) }

    fn row(&mut self, ui: &mut Ui, title: &str, about: &str, control: impl FnOnce(&mut Ui)) {
        if !self.fits(&format!("{title} {about}")) { return }
        self.line(ui);
        const ROOM: f32 = 230.0;
        let width = (ui.available_width() - ROOM).max(120.0);
        let title = one_line(ui, title, bold(15.0), paper(), width);
        let about = (!about.is_empty()).then(|| ui.painter().layout(about.into(), body(13.0), dim(), width));
        let tall = title.size().y + about.as_ref().map_or(0.0, |a| a.size().y + 3.0);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), (tall + 26.0).max(58.0)), Sense::hover());
        r.widget_info(|| WidgetInfo::labeled(Role::Label, true, title.text()));
        let at = pos2(rect.left(), rect.center().y - tall / 2.0);
        let below = at + vec2(0.0, title.size().y + 3.0);
        ui.painter().galley(at, title.clone(), paper());
        if let Some(a) = about { ui.painter().galley(below, a, dim()) }
        // on its own, so the next row starts below this one, however low the control is
        control(&mut ui.new_child(UiBuilder::new().id_salt(self.shown).max_rect(rect.with_min_x(rect.right() - ROOM + 16.0)).layout(Layout::right_to_left(Align::Center))));
    }

    /// Between two rows.
    fn line(&mut self, ui: &mut Ui) {
        if self.shown > 0 { let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover()); ui.painter().rect_filled(r, 0.0, rule()); }
        self.shown += 1;
    }

    fn switch(&mut self, ui: &mut Ui, title: &str, about: &str, on: &mut bool) -> bool {
        let mut pressed = false;
        self.row(ui, title, about, |ui| {
            let (rect, r) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
            let r = r.on_hover_cursor(CursorIcon::PointingHand);
            pressed = r.clicked();
            if pressed { *on = !*on }
            r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *on, title));
            let lit = glide(ui.ctx(), r.id.with("lit"), *on, 0.18);
            ui.painter().rect_filled(rect, 12.0, tone(60, 200).lerp_to_gamma(paper(), lit));
            ui.painter().circle_filled(pos2(egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, lit), rect.center().y), 9.0, Color32::WHITE.lerp_to_gamma(ink(), lit));
            if r.has_focus() { ui.painter().rect_stroke(rect.expand(3.0), 15.0, Stroke::new(2.0, paper()), egui::StrokeKind::Inside); }
        });
        pressed
    }
}

/// A button, light on the card's grey.
fn button(ui: &mut Ui, text: &str) -> bool {
    ui.add(egui::Button::new(RichText::new(text).font(bold(14.0))).fill(rule())).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// A button for what can't be undone: the first press asks, the second does it.
fn careful(ui: &mut Ui, sure: &mut Option<&'static str>, text: &'static str) -> bool {
    let asked = *sure == Some(text);
    if !button(ui, if asked { "Press again to confirm" } else { text }) { return false }
    *sure = (!asked).then_some(text);
    asked
}

fn choice(ui: &mut Ui, now: &str, all: &[&str]) -> Option<usize> {
    let mut picked = None;
    let r = ui.add(egui::Button::new(RichText::new(now).font(bold(14.0))).fill(rule()).truncate()).on_hover_cursor(CursorIcon::PointingHand);
    Popup::menu(&r).show(|ui| for (i, name) in all.iter().enumerate() { if menu_item(ui, name, *name == now) { picked = Some(i) } });
    picked
}

fn megabytes(bytes: u64) -> String { if bytes >= 1 << 30 { format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64) } else { format!("{} MB", (bytes as f64 / (1u64 << 20) as f64).ceil()) } }

fn explorer(path: std::path::PathBuf) { let _ = std::fs::create_dir_all(&path); let _ = std::process::Command::new("explorer").arg(path).spawn(); }

impl App {
    pub(super) fn settings_sheet(&mut self, ui: &mut Ui) -> Option<Act> {
        let near = glide(ui.ctx(), egui::Id::unique("settings near"), self.settings.open, 0.18);
        if near == 0.0 { return None }
        let mut act = None;
        let all = ui.max_rect();
        // the window's own buttons and the player bar stay in use
        let room = Rect::from_min_max(all.min + vec2(0.0, 44.0), all.max - vec2(0.0, if self.queue.is_empty() { 0.0 } else { 84.0 }));
        let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::unique("settings"));
        ui.ctx().layer_painter(layer).rect_filled(all, 0.0, Color32::from_black_alpha((120.0 * near) as u8));
        egui::Area::new(layer.id).order(egui::Order::Middle).fixed_pos(room.min).constrain(false).fade_in(false).show(ui.ctx(), |ui| {
            ui.multiply_opacity(near);
            let around = ui.allocate_rect(room, Sense::click());
            let sheet = Rect::from_center_size(room.center() + vec2(0.0, 12.0 * (1.0 - near)), (room.size() - vec2(56.0, 16.0)).min(vec2(1080.0, 820.0)));
            ui.interact(sheet, ui.scope_id().with("sheet"), Sense::click()); // clicks on the sheet aren't around it
            if around.clicked() || Popup::is_any_open(ui.ctx()).eq(&false) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) { self.settings.open = false }
            ui.painter().rect(sheet, 14.0, ink(), Stroke::new(1.0, rule()), egui::StrokeKind::Outside);
            let side = sheet.with_max_x(sheet.left() + 224.0);
            ui.painter().rect_filled(side, CornerRadius { nw: 14, sw: 14, ne: 0, se: 0 }, lift());
            let main = sheet.with_min_x(side.right());
            ui.scope_builder(UiBuilder::new().max_rect(side.shrink2(vec2(12.0, 14.0))), |ui| self.categories(ui));

            let head = Rect::from_min_size(main.min, vec2(main.width(), 54.0));
            ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, rule()));
            let finding = !self.settings.find.trim().is_empty();
            let name = if finding { "Search results" } else { GROUPS.iter().flat_map(|g| g.1).find(|t| t.0 == self.settings.tab).unwrap().1 };
            ui.scope_builder(UiBuilder::new().max_rect(head.shrink2(vec2(24.0, 0.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.label(RichText::new("Settings").color(dim()));
                let (arrow, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                draw(ui, arrow.center(), sign::RIGHT, 13.0, dim());
                ui.label(RichText::new(name).font(bold(15.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| if icon(ui, sign::CLOSE, "Close settings", true, false) { self.settings.open = false });
            });

            ui.scope_builder(UiBuilder::new().max_rect(main.with_min_y(head.bottom() + 1.0)), |ui| {
                ScrollArea::vertical().id_salt(("settings", self.settings.tab, finding)).auto_shrink(false).show(ui, |ui| {
                    let margin = ((ui.available_width() - 720.0) / 2.0).max(24.0) as i8;
                    Frame::new().inner_margin(Margin { left: margin, right: margin, top: 20, bottom: 20 }).show(ui, |ui| {
                        Frame::new().fill(lift()).corner_radius(12.0).inner_margin(Margin::symmetric(20, 4)).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.set_width(ui.available_width());
                            let find = self.settings.find.clone();
                            let mut rows = Rows { find: &find, shown: 0 };
                            if finding { for (tab, ..) in GROUPS.iter().flat_map(|g| g.1) { act = act.take().or(self.rows(ui, *tab, &mut rows)) } }
                            else { act = self.rows(ui, self.settings.tab, &mut rows) }
                            if rows.shown == 0 { ui.add_space(16.0); ui.label(RichText::new("No settings match.").color(dim())); ui.add_space(16.0) }
                        });
                    });
                });
            });
        });
        // it leads somewhere else
        if act.is_some() { self.settings.open = false }
        act
    }

    fn categories(&mut self, ui: &mut Ui) {
        let find = ui.add(TextEdit::singleline(&mut self.settings.find).hint_text("Search settings").desired_width(f32::INFINITY).background_color(rule()).margin(Margin { left: 32, right: 12, top: 7, bottom: 7 }));
        draw(ui, find.rect.left_center() + vec2(17.0, 0.0), sign::FIND, 15.0, dim());
        ui.add_space(6.0);
        ScrollArea::vertical().id_salt("categories").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (group, tabs) in GROUPS {
                ui.add_space(8.0);
                ui.horizontal(|ui| { ui.add_space(10.0); ui.label(RichText::new(group).font(bold(12.5)).color(dim())) });
                ui.add_space(4.0);
                for (tab, name, sign) in tabs {
                    let on = self.settings.tab == *tab && self.settings.find.trim().is_empty();
                    if nav(ui, name, *sign, on).clicked() { self.settings.find.clear(); self.show_tab(*tab) }
                }
            }
        });
    }

    fn show_tab(&mut self, tab: Tab) { (self.settings.tab, self.settings.sure) = (tab, None); }

    pub fn open_settings(&mut self) {
        if self.on_stage() { self.side = None }
        (self.settings.open, self.settings.sure) = (true, None);
        self.settings.find.clear();
        self.ask_outputs();
    }

    fn rows(&mut self, ui: &mut Ui, tab: Tab, rows: &mut Rows) -> Option<Act> {
        let mut act = None;
        let mut keep = false;
        match tab {
            Playback => {
                if rows.switch(ui, "Autoplay", "Keep playing similar songs when the queue ends.", &mut self.saved.autoplay) {
                    keep = true;
                    if self.saved.autoplay && self.at + 1 == self.queue.len() && self.session.role != Some(session::Role::Guest) { self.more() }
                }
                rows.switch(ui, "Repeat this song", "Play the same song again when it ends, until Kasic closes.", &mut self.repeat);
            }
            Sound => {
                rows.row(ui, "Volume", "", |ui| if slider(ui, &mut self.saved.volume, 1.0, 180.0, true).changed() { self.muted = None; self.player.set_volume(self.saved.volume); keep = true });
                rows.row(ui, "Play on", "The speakers or headphones Kasic plays on. When they're gone, it goes on with the ones Windows uses.", |ui| {
                    const AUTO: &str = "Windows default";
                    let names: Vec<&str> = std::iter::once(AUTO).chain(self.settings.outputs.iter().map(|n| n.as_str())).collect();
                    let picked = choice(ui, self.saved.output.as_deref().unwrap_or(AUTO), &names).map(|i| (i > 0).then(|| names[i].to_string()));
                    if let Some(output) = picked { self.saved.output = output.clone(); self.error = self.player.set_output(output).err(); keep = true }
                });
                if rows.switch(ui, "Mono audio", "The same sound in both ears: for one earbud, or hearing in one ear.", &mut self.saved.tune.mono) { self.player.tune.set(self.saved.tune); keep = true }
            }
            Equalizer => if rows.fits("Equalizer preset bands bass treble sound") {
                let now = PRESETS.iter().find(|p| p.1 == self.saved.tune.bands).map_or("Custom", |p| p.0);
                let found = std::mem::take(&mut rows.find);
                rows.row(ui, "Equalizer", "Only what you hear changes, not downloads or what friends hear in Listen together.", |ui|
                    if let Some(i) = choice(ui, now, &PRESETS.map(|p| p.0)) { self.saved.tune.bands = PRESETS[i].1; keep = true });
                rows.find = found;
                rows.line(ui);
                ui.add_space(18.0);
                let wide = ui.available_width() / BANDS.len() as f32;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (hz, db) in BANDS.iter().zip(&mut self.saved.tune.bands) {
                        let name = if *hz >= 1000.0 { format!("{}k", hz / 1000.0) } else { hz.to_string() };
                        ui.allocate_ui_with_layout(vec2(wide, 214.0), Layout::top_down(Align::Center), |ui| {
                            ui.label(RichText::new(if *db == 0.0 { "0".into() } else { format!("{db:+.0}") }).size(12.0).color(dim()));
                            ui.add_space(6.0);
                            ui.spacing_mut().slider_width = 150.0;
                            let v = ui.visuals_mut();
                            for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] { (w.bg_fill, w.fg_stroke) = (rule(), Stroke::new(3.0, paper())) }
                            let thick = ui.text_style_height(&egui::TextStyle::Body).max(ui.spacing().interact_size.y);
                            let r = ui.allocate_ui(vec2(thick, 150.0), |ui| ui.add(Slider::new(db, -MOST..=MOST).vertical().step_by(1.0).show_value(false).handle_shape(egui::style::HandleShape::Circle))).inner;
                            r.widget_info(|| WidgetInfo::slider(true, *db as f64, format!("{name} Hz")));
                            keep |= r.changed();
                            ui.add_space(6.0);
                            ui.label(RichText::new(&name).size(12.0).color(dim()));
                        });
                    }
                });
                ui.add_space(10.0);
                if keep { self.player.tune.set(self.saved.tune) }
            }
            Lyrics => {
                for (i, (title, about, on)) in [("Romanize", "Adds a line in Latin letters, made on this PC.", &mut self.saved.romanize), ("Translate", "Adds a line in Windows' language. The lyrics are sent to Unison and Google Translate.", &mut self.saved.translate)].into_iter().enumerate() {
                    if rows.switch(ui, title, about, on) { keep = true; if self.extras[i].is_none() { self.extras_for[i] = 0 } }
                }
                keep |= rows.switch(ui, "Chords", "Major and minor chords above the lyrics, heard from the song on this PC. A guess: check them by ear.", &mut self.saved.chords);
                if rows.switch(ui, "Karaoke", "Takes the singer out until Kasic closes. It works on this PC, after a one-time download of 42 MB.", &mut self.saved.tune.karaoke) { self.sing() }
                rows.row(ui, "Text size", "How big the lyrics are.", |ui| {
                    let mut size = self.saved.lyric_size - 0.6;
                    ui.label(RichText::new(format!("{:.0}%", self.saved.lyric_size * 100.0)).size(13.0).color(dim()));
                    if slider(ui, &mut size, 0.8, 140.0, true).changed() { self.saved.lyric_size = ((size + 0.6) * 20.0).round() / 20.0; keep = true }
                });
                keep |= rows.switch(ui, "Blur sung lines", "Lines already sung go soft. The mouse over the lyrics makes them sharp.", &mut self.saved.lyric_blur);
            }
            Content => keep |= rows.switch(ui, "Hide explicit songs", "Leaves songs marked E out of pages and search. A page already open changes when you reload it. Similar songs after the queue can still be explicit: YouTube doesn't mark those.", &mut self.saved.clean),
            General => {
                const THEMES: [&str; 3] = ["As Windows", "Light", "Dark"];
                rows.row(ui, "Theme", "The lyrics are always light on dark.", |ui| if let Some(i) = choice(ui, THEMES[self.saved.theme as usize], &THEMES) { self.saved.theme = i as u8; keep = true });
                if account::signed_in() {
                    rows.row(ui, self.account.as_deref().unwrap_or("Your account"), "Signed in with Google. The sign-in stays on this PC, encrypted by Windows.", |ui| if button(ui, "Sign out") { act = Some(Act::SignOut) });
                } else {
                    rows.row(ui, "Account", "Sign in with Google for your likes, playlists and history.", |ui| if button(ui, "Sign in") { act = Some(Act::SignIn) });
                }
                rows.row(ui, "Your name", "What friends see in Listen together.", |ui| {
                    let r = ui.add(TextEdit::singleline(&mut self.saved.name).hint_text("Your name").desired_width(190.0).background_color(rule()).margin(Margin::symmetric(12, 7)));
                    if r.changed() { self.saved.name = self.saved.name.chars().take(40).collect(); keep = true }
                });
                if rows.switch(ui, "Ask before letting people in", "When you host Listen together, you choose who joins.", &mut self.saved.approve) { self.session.set_approve(self.saved.approve); keep = true }
            }
            Downloads => {
                let count = self.saved.downloads.len();
                if self.settings.size.0 != count { self.settings.size = (count, store::downloads_size()) }
                let about = match count { 0 => "Nothing downloaded yet.".into(), n => format!("{n} {}, {}. They play without internet.", if n == 1 { "song" } else { "songs" }, megabytes(self.settings.size.1)) };
                rows.row(ui, "On this PC", &about, |ui| if button(ui, "Show") { act = Some(Act::Open(Place::Downloads)) });
                rows.row(ui, "Download folder", "The files only play in Kasic.", |ui| if button(ui, "Open") { explorer(store::dir().join("downloads")) });
                if count + self.saved.getting.len() > 0 { rows.row(ui, "Remove all downloads", "Also stops the ones still to come.", |ui| if careful(ui, &mut self.settings.sure, "Remove all") { self.remove_downloads() }) }
            }
            Shortcuts => {
                for (what, keys) in KEYS { rows.row(ui, what, "", |ui| { ui.label(RichText::new(keys).monospace().size(13.0).color(dim())); }) }
                rows.row(ui, "Media keys", "The ones on your keyboard or headphones work too.", |_| {});
            }
            Advanced => {
                rows.row(ui, "Kept translations", "Kasic keeps them, so each song is asked for once.", |ui| if careful(ui, &mut self.settings.sure, "Clear") { store::clear_extras(); self.tell("Kept translations cleared") });
                rows.row(ui, "Kasic's folder", "Settings, likes and downloads on this PC.", |ui| if button(ui, "Open") { explorer(store::dir()) });
                rows.row(ui, "Reset settings", "Your sign-in, name, likes and downloads stay.", |ui| if careful(ui, &mut self.settings.sure, "Reset") {
                    self.saved.reset();
                    self.muted = None;
                    self.apply_sound();
                    self.session.set_approve(self.saved.approve);
                    keep = true;
                    self.tell("Settings are back to how they came");
                });
            }
            About => {
                rows.row(ui, concat!("Kasic ", env!("CARGO_PKG_VERSION")), "YouTube Music, in black and white.", |ui| if button(ui, "Newest version") { ui.ctx().open_url(egui::OpenUrl::new_tab(RELEASES)) });
                rows.row(ui, "Source code", "Free software, GPL-3.0.", |ui| if button(ui, "GitHub") { ui.ctx().open_url(egui::OpenUrl::new_tab(SOURCE)) });
                rows.row(ui, "Lyrics", "Unison, LRCLIB and YouTube Music. Translations by Unison and Google Translate.", |_| {});
                rows.row(ui, "Latin letters", "lyric-romanizer (MIT), with kuromoji's Japanese dictionary (Apache-2.0).", |_| {});
                rows.row(ui, "Fonts and icons", "Schibsted Grotesk and IBM Plex Mono (SIL OFL 1.1), Phosphor Icons (MIT).", |_| {});
            }
        }
        if keep { self.keep() }
        act
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn search_finds_rows() {
        let rows = |find| Rows { find, shown: 0 };
        assert!(rows("").fits("Mono audio") && rows("AUDIO mono").fits("Mono audio") && !rows("audio bass").fits("Mono audio"));
        assert_eq!([0, 1, 1 << 20, 3 << 29].map(megabytes), ["0 MB", "1 MB", "1 MB", "1.5 GB"]);
    }
}
