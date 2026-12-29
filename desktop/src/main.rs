#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod account;
mod art;
mod chords;
mod http2;
mod invites;
mod karaoke;
mod lyrics;
mod media;
mod player;
mod romanizer;
mod session;
mod signin;
mod store;
mod stream;
mod tune;
mod ui;
mod yt;

use eframe::egui::{self, Key, Modifiers};
use lyrics::Lyrics;
use session::{Ask, Now, Role, Session};
use std::{hash::{BuildHasher, RandomState}, sync::{Arc, atomic::{AtomicU64, Ordering::Relaxed}, mpsc}, thread, time::{Duration, Instant}};
use yt::{Item, Kind, Page, Place, Res, Shelf, Song};

const HOME: &str = "FEmusic_home";
const EXPLORE: &str = "FEmusic_explore";

/// What background work sends back. The number says what it was for: answers to something the listener has left are dropped.
enum Msg {
    Page(u64, Res<Page>), More(u64, Res<Page>), Audio(u64, Res<(player::Sound, Duration)>), Radio(u64, Res<Vec<Song>>), Lyrics(u64, Option<Lyrics>),
    Extra(u64, lyrics::Extra, Res<Vec<lyrics::Line>>), Liked(u64, Option<bool>), Sent(Vec<String>), Invited(String), Karaoke(Res<()>), Ended(String), Chords(u64, Res<Vec<(Duration, chords::Chord)>>), Saved(Song, Res<Duration>), Name(Option<String>), Notice(String), Outputs(Vec<String>), Key(souvlaki::MediaControlEvent),
}

/// What a click asks for.
enum Act {
    Open(Place), Play(Vec<Song>, usize), Jump(usize), Next(Song), Queue(Song), Toggle, Skip, Back, Seek(Duration), Shuffle, Leave, Forward, Reload, More,
    Like, Download(Vec<Song>), Delete(String), SignIn, Sing, SignOut,
}

struct View {
    place: Place, id: u64, page: Option<Res<Page>>,
    /// the page's next part: on its way, or why it didn't come
    more: Option<Res<()>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Side { Queue, Lyrics, Together }

struct App {
    ctx: egui::Context,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    art: art::Art,
    player: player::Player,
    /// the page on screen is the last one; Back drops it
    views: Vec<View>,
    /// pages Back left, for Forward
    ahead: Vec<View>,
    query: String,
    queue: Vec<Song>,
    /// The songs autoplay put in the queue: what the listener adds goes before them.
    radio: std::collections::HashSet<String>,
    at: usize,
    ids: u64,
    song_id: u64,
    queue_id: u64,
    length: Duration,
    loading: bool,
    error: Option<String>,
    /// None while looking, Some(None) when nobody has them
    lyrics: Option<Option<Lyrics>>,
    lyric_line: Option<usize>,
    side: Option<Side>,
    saved: store::Saved,
    /// settings changed, not written yet
    unsaved: Option<Instant>,
    /// the lyrics in Latin letters, and in the listener's language, line by line
    extras: [Option<Vec<lyrics::Line>>; 2],
    /// when each chord starts, once they're known, and the song they were last asked for
    chords: Option<Vec<(Duration, chords::Chord)>>,
    chords_for: u64,
    /// one of their switches was just pressed: say so if there's nothing to add
    extra_pressed: bool,
    /// the song each was last asked for
    extras_for: [u64; 2],
    /// the first song of `saved.getting` is on its way
    downloading: bool,
    /// the hidden page making Latin letters, until it answers
    romanizer: Option<romanizer::Romanizer>,
    /// `song_id` for the threads that load: a song skipped meanwhile isn't worth loading
    wanted: Arc<AtomicU64>,
    started: Option<Instant>,
    /// a long song's links ran out: go on where it was, playing or not
    resume: Option<bool>,
    resumed: Option<Instant>,
    /// songs in a row that YouTube wouldn't play
    failed: u8,
    /// the song whose heart was pressed last: the account's answer about it is older than that
    hearted: u64,
    /// guest: paused here while the host played, so the next song waits too
    hold: bool,
    session: Session,
    media: Option<media::Media>,
    /// guest: what the host plays
    host_now: Option<Now>,
    /// what's typed in Listen together
    invite: String,
    /// the invite last looked up at the relay
    peeked: String,
    /// Google's sign-in page, while it's open
    web: Option<signin::SignIn>,
    signing_in: bool,
    account: Option<String>,
    /// a short message above the player bar
    notice: Option<(String, Instant)>,
    /// how light the window is now, 0 to 1
    light: Option<f32>,
    /// the level to go back to while muted
    muted: Option<f32>,
    /// play the same song again when it ends
    repeat: bool,
    settings: ui::settings::Settings,
    /// where the seek handle is while it's being dragged
    drag: Option<f32>,
}

impl App {
    fn new(cc: &eframe::CreationContext, links: mpsc::Receiver<String>) -> Self {
        ui::fonts(&cc.egui_ctx);
        let (saved, trouble) = store::Saved::load();
        let mut app = App::empty(&cc.egui_ctx, saved);
        if let Some(t) = trouble { app.tell(t) }
        // left from an earlier sign-in; Windows keeps it locked until Kasic closes
        let _ = std::fs::remove_dir_all(store::dir().join("webview"));
        app.apply_sound();
        let (tx, ctx) = (app.tx.clone(), app.ctx.clone());
        let (invited, wake) = (app.tx.clone(), app.ctx.clone());
        thread::spawn(move || for link in links { let _ = invited.send(Msg::Invited(link)); wake.request_repaint() });
        if let Some(link) = std::env::args_os().nth(1).and_then(|a| a.into_string().ok()) { app.invited(&link) }
        app.media = media::Media::new(cc, move |e| { let _ = tx.send(Msg::Key(e)); ctx.request_repaint() });
        app.ask_name();
        app.send_likes();
        app.download_next();
        app.open(Place::Browse(HOME.into(), None));
        app
    }

    /// An invite link was opened: show it, for the user to say Join.
    fn invited(&mut self, link: &str) {
        let Some(token) = session::invite(link) else { return };
        if self.session.role.is_some() { self.tell("Leave the session you're in first, then open the invite again"); return }
        (self.invite, self.peeked) = (format!("https://kasic.kaye.my.id/join#{token}"), String::new());
        (self.side, self.settings.open) = (Some(Side::Together), false);
    }

    fn apply_sound(&mut self) {
        self.player.set_volume(self.saved.volume);
        self.player.tune.set(self.saved.tune);
        self.error = self.player.set_output(self.saved.output.clone()).err();
    }

    /// Karaoke was switched on or off.
    fn sing(&mut self) {
        self.player.tune.set(self.saved.tune);
        if !self.saved.tune.karaoke { return }
        if self.player.loaded() && self.player.whole().is_none() { self.tell("Karaoke works for songs up to 15 minutes") }
        else if !karaoke::installed() { self.tell("Getting karaoke ready: a one-time download of 42 MB") }
        let shared = self.player.tune.clone();
        self.work(move || Msg::Karaoke(karaoke::run(&shared)));
    }

    /// Asking Windows can take a moment.
    fn ask_outputs(&self) { self.work(|| Msg::Outputs(player::outputs())) }

    fn remove_downloads(&mut self) {
        for (s, _) in self.saved.downloads.drain(..) { store::delete_song(&s.id) }
        self.saved.getting.clear();
        self.keep();
        self.list_downloads();
        self.tell("All downloads removed");
    }

    fn empty(ctx: &egui::Context, saved: store::Saved) -> Self {
        let (tx, rx) = mpsc::channel();
        App {
            ctx: ctx.clone(), tx, rx, art: art::Art::new(ctx), player: Default::default(), views: vec![], ahead: vec![], query: String::new(),
            queue: vec![], radio: Default::default(), at: 0, ids: 0, song_id: 0, queue_id: 0, length: Duration::ZERO, loading: false, error: None,
            lyrics: None, lyric_line: None, side: None, muted: None, repeat: false, settings: Default::default(), drag: None,
            saved, unsaved: None, extras: [None, None], extras_for: [0; 2], chords: None, chords_for: 0, extra_pressed: false, downloading: false, romanizer: None, wanted: Default::default(), started: None, resume: None, resumed: None, failed: 0, hearted: 0, hold: false, session: Session::default(), media: None, host_now: None,
            invite: String::new(), peeked: String::new(), web: None, signing_in: false, account: None, notice: None, light: None,
        }
    }

    /// The lyrics fill the window.
    fn on_stage(&self) -> bool { self.side == Some(Side::Lyrics) && !self.queue.is_empty() }

    fn id(&mut self) -> u64 { self.ids += 1; self.ids }

    fn work(&self, job: impl FnOnce() -> Msg + Send + 'static) {
        if cfg!(test) { return } // tests never go online as this PC's user
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || { let _ = tx.send(job()); ctx.request_repaint(); });
    }

    fn open(&mut self, place: Place) {
        let id = self.id();
        self.ahead.clear();
        if self.views.len() >= 50 { self.views.remove(0); }
        self.views.push(View { place: place.clone(), id, page: None, more: None });
        if place == Place::Downloads { self.list_downloads() } else { self.work(move || Msg::Page(id, yt::open(&place))) }
    }

    /// Hands the account the likes made while signed out. What fails stays for the next start.
    fn send_likes(&self) {
        if self.saved.unsent.is_empty() || !account::signed_in() { return }
        let likes = self.saved.unsent.clone();
        self.work(move || Msg::Sent(likes.into_iter().take_while(|id| yt::like(id, true).is_ok()).collect()))
    }

    fn ask_name(&self) { if account::signed_in() { self.work(|| Msg::Name(yt::name())) } }
    fn wake(&self) -> impl Fn() + Send + 'static { let ctx = self.ctx.clone(); move || ctx.request_repaint() }
    fn tell(&mut self, text: impl Into<String>) { self.notice = Some((text.into(), Instant::now())) }
    /// Settings changed: written a moment later, so dragging the volume doesn't write a file at every step.
    fn keep(&mut self) { self.unsaved.get_or_insert_with(Instant::now); }

    fn list_downloads(&mut self) {
        let songs = self.saved.downloads.len();
        let mut subtitle = format!("{songs} {} on this PC", if songs == 1 { "song" } else { "songs" });
        if !self.saved.getting.is_empty() { subtitle += &format!(" • {} downloading", self.saved.getting.len()) }
        let items: Vec<Item> = self.saved.downloads.iter().rev().map(|(s, _)| Item { title: s.title.clone(), subtitle: s.artist.clone(), artist: Some(s.artist.clone()), thumb: s.thumb.clone(), video_id: Some(s.id.clone()), ..Default::default() }).collect();
        let shelves = if items.is_empty() { vec![] } else { vec![Shelf { title: String::new(), items, kind: Kind::List, more: None }] };
        let page = Page { title: "Downloads".into(), subtitle, shelves, ..Default::default() };
        for v in self.views.iter_mut().chain(&mut self.ahead).filter(|v| v.place == Place::Downloads) { v.page = Some(Ok(page.clone())) }
    }

    /// One at a time: a whole playlist at once would make YouTube turn this PC away.
    fn download_next(&mut self) {
        self.list_downloads();
        let Some(song) = self.saved.getting.front().cloned() else { return };
        self.downloading = true;
        self.work(move || { let r = yt::audio(&song.id).and_then(|(data, length)| store::write_song(&song.id, &data).map(|_| length)); Msg::Saved(song, r) });
    }

    /// Loads and plays the queue's current song.
    fn start(&mut self) {
        self.player.stop();
        // a key is chosen for one song
        self.saved.tune.key = 0;
        self.player.tune.set(self.saved.tune);
        self.song_id = self.id();
        self.wanted.store(self.song_id, Relaxed);
        (self.romanizer, self.resume) = (None, None);
        (self.loading, self.error, self.length) = (true, None, Duration::ZERO);
        (self.lyrics, self.lyric_line, self.drag, self.extras, self.chords) = (None, None, None, [None, None], None);
        let (id, video) = (self.song_id, self.queue[self.at].id.clone());
        let saved = self.saved.download(&video);
        // skipping fast: wait for the song it ends on, rather than load them all
        let fast = self.started.replace(Instant::now()).is_some_and(|t| t.elapsed() < Duration::from_secs(1));
        let wanted = self.wanted.clone();
        let still = move || { if fast { thread::sleep(Duration::from_millis(400)) } wanted.load(Relaxed) == id };
        if account::signed_in() { let (video, still) = (video.clone(), still.clone()); self.work(move || Msg::Liked(id, if still() { yt::liked(&video) } else { None })) }
        self.work(move || Msg::Audio(id, match saved.and_then(|d| Some((player::Sound::Whole(store::read_song(&video)?.into()), d))) {
            Some(song) => Ok(song),
            None if still() => yt::sound(&video),
            None => Err(String::new()), // nobody hears it: the song is another one now
        }));
        // a guest's queue is the host's
        if self.saved.autoplay && self.at + 1 == self.queue.len() && self.session.role != Some(Role::Guest) { self.more() }
    }

    /// Loads the song again, to go on where it stopped.
    fn load_again(&mut self) {
        (self.loading, self.error, self.resumed) = (true, None, Some(Instant::now()));
        let (id, video) = (self.song_id, self.queue[self.at].id.clone());
        self.work(move || Msg::Audio(id, yt::sound(&video)));
    }

    /// Keeps the music going: songs like the last one go to the end of the queue.
    fn more(&mut self) {
        let (id, video) = (self.queue_id, self.queue[self.at].id.clone());
        self.work(move || Msg::Radio(id, yt::radio(&video)));
    }

    fn next_song(&mut self) { if self.at + 1 < self.queue.len() { self.at += 1; self.start() } }

    /// Guest: be where the host is.
    fn follow(&mut self, songs: Vec<Song>, now: Now, turn: Option<bool>) {
        let paused = if self.loading { self.hold } else { self.player.loaded() && !self.player.playing() && !self.player.finished() && self.host_now.is_some_and(|n| n.playing) };
        self.hold = paused && turn != Some(true);
        // a song that failed isn't asked for again at every message, unless the connection was the trouble
        let same = self.player.loaded() || self.loading || self.error.as_deref().is_some_and(|e| e != yt::OFFLINE);
        let same = same && self.queue.get(self.at).is_some_and(|s| s.id == songs[now.index].id);
        (self.queue, self.at, self.host_now) = (songs, now.index, Some(now));
        if !same { self.queue_id = self.id(); self.radio.clear(); self.start(); return }
        if let Some(play) = turn && self.player.loaded() && !self.player.finished() && self.player.playing() != play { self.error = self.player.toggle().err() }
        // the host plays the song again
        if self.player.finished() && now.playing && self.session.expected(now) + 2.0 < self.length.as_secs_f64() { self.error = self.player.restart().err() }
        self.catch_up();
    }

    fn catch_up(&mut self) {
        let Some(now) = self.host_now.filter(|_| self.session.listening() && self.player.loaded() && !self.player.waiting() && !self.player.finished()) else { return };
        // paused here only: catch up when it plays again
        if now.playing && !self.player.playing() { return }
        let to = self.session.expected(now);
        if to < self.length.as_secs_f64() && session::drifted(self.player.position().as_secs_f64(), to) { self.player.seek(Duration::from_secs_f64(to.max(0.0))) }
    }

    fn act(&mut self, act: Act) {
        if self.session.listening() {
            let (song, next) = match &act {
                Act::Play(songs, at) => (songs.get(*at), false),
                Act::Queue(s) => (Some(s), false),
                Act::Next(s) => (Some(s), true),
                Act::Jump(_) | Act::Skip | Act::Back | Act::Seek(_) | Act::Shuffle => return self.tell("The host picks the song and the moment"),
                _ => (None, false),
            };
            if let Some(s) = song { self.session.add(s, next); let text = format!("Sent to the host: {}", s.title); return self.tell(text) }
        }
        match act {
            Act::Open(p) => self.open(p),
            Act::Leave => if self.views.len() > 1 { self.ahead.extend(self.views.pop()) },
            Act::Forward => self.views.extend(self.ahead.pop()),
            Act::Shuffle => if self.at + 1 < self.queue.len() { shuffle(&mut self.queue[self.at + 1..]) },
            Act::Reload => { self.art.retry(); if let Some(v) = self.views.pop() { self.open(v.place) } }
            Act::More => if let Some(v) = self.views.last_mut() && let Some(Ok(Page { next: Some(next), .. })) = &v.page {
                let (id, next) = (v.id, next.clone());
                v.more = Some(Ok(()));
                self.work(move || Msg::More(id, yt::more(&next)));
            },
            Act::Play(songs, at) => { self.queue_id = self.id(); self.radio.clear(); (self.queue, self.at) = (songs, at); self.start() }
            Act::Jump(at) => { self.at = at; self.start() }
            Act::Next(s) if !self.queue.is_empty() => { self.tell(format!("Plays next: {}", s.title)); self.radio.remove(&s.id); self.queue.insert(self.at + 1, s) }
            Act::Queue(s) if !self.queue.is_empty() => {
                self.tell(format!("Added to queue: {}", s.title));
                let ahead = self.queue.iter().skip(self.at + 1).take_while(|q| !self.radio.contains(&q.id)).count();
                self.radio.remove(&s.id);
                self.queue.insert(self.at + 1 + ahead, s)
            }
            Act::Next(s) | Act::Queue(s) => self.act(Act::Play(vec![s], 0)),
            Act::Skip => self.next_song(),
            // like every player: the first press goes to the start of the song
            Act::Back => if self.at == 0 || self.player.position().as_secs() >= 3 { self.player.seek(Duration::ZERO) } else { self.at -= 1; self.start() },
            Act::Seek(to) => self.player.seek(to),
            Act::Toggle if self.player.loaded() => { self.error = self.player.toggle().err(); self.catch_up() }
            Act::Toggle => if self.error.is_some() { if self.resume.is_some() { self.resume = Some(true); self.load_again() } else { self.start() } },
            Act::Like => if let Some(id) = self.queue.get(self.at).map(|s| s.id.clone()) {
                let on = !self.saved.likes.remove(&id);
                if on { self.saved.likes.insert(id.clone()); }
                if on && !account::signed_in() { self.saved.unsent.insert(id.clone()); } else { self.saved.unsent.remove(&id); }
                self.hearted = self.song_id;
                self.keep();
                if account::signed_in() { self.work(move || match yt::like(&id, on) { Ok(()) => Msg::Liked(0, None), Err(e) => Msg::Notice(format!("The like didn't reach your account. {e}")) }) }
            }
            Act::Download(songs) => {
                for s in songs { if self.saved.download(&s.id).is_none() && !self.saved.getting.iter().any(|g| g.id == s.id) { self.saved.getting.push_back(s) } }
                match self.saved.getting.len() { 0 => self.tell("Already downloaded"), 1 => self.tell("Downloading…"), n => self.tell(format!("Downloading {n} songs…")) }
                self.keep();
                if self.downloading { self.list_downloads() } else { self.download_next() }
            }
            Act::Delete(id) => { self.saved.downloads.retain(|(s, _)| s.id != id); store::delete_song(&id); self.keep(); self.list_downloads(); self.tell("Download removed") }
            Act::SignIn => self.signing_in = true,
            Act::Sing => self.sing(),
            Act::SignOut => { account::sign_out(); self.account = None; self.fresh() }
        }
    }

    /// Signed in or out: every page looks different now.
    fn fresh(&mut self) { self.views.clear(); self.open(Place::Library) }

    fn receive(&mut self, msg: Msg) {
        if account::just_ended() { self.account = None; self.tell("Google ended your sign-in. Sign in again.") }
        match msg {
            Msg::Page(id, page) => if let Some(v) = self.views.iter_mut().find(|v| v.id == id) { v.page = Some(if self.saved.clean { page.map(Page::clean) } else { page }) },
            Msg::More(id, part) => if let Some(v) = self.views.iter_mut().chain(&mut self.ahead).find(|v| v.id == id) {
                v.more = part.map(|p| if let Some(Ok(page)) = &mut v.page { page.add(if self.saved.clean { p.clean() } else { p }) }).err().map(Err);
            },
            Msg::Audio(id, song) if id == self.song_id => {
                self.loading = false;
                // YouTube won't play it: a queue goes on without it. Not when nothing would play
                let bad = song.as_ref().is_err_and(|e| !yt::passing(e)) && self.resume.is_none() && !self.session.listening();
                self.failed = if song.is_ok() { 0 } else { self.failed.saturating_add(1) };
                match song.and_then(|(data, length)| { self.length = length; let at = self.player.position(); self.player.load(data, at, self.resume != Some(false)) }) {
                    Ok(()) if self.resume.take().is_some() => self.catch_up(),
                    Ok(()) => {
                        if self.session.listening() && (self.hold || self.host_now.is_some_and(|n| !n.playing)) { self.error = self.player.toggle().err() }
                        self.catch_up();
                        let (song, length) = (self.queue[self.at].clone(), self.length); self.work(move || Msg::Lyrics(id, lyrics::fetch(&song, length)))
                    }
                    Err(e) if bad && self.failed < 3 && self.at + 1 < self.queue.len() => {
                        self.tell(format!("Skipped {}. {e}", self.queue[self.at].title));
                        self.next_song();
                    }
                    Err(e) => { self.error = Some(e); self.failed = 0; self.lyrics.get_or_insert(None); }
                }
            }
            Msg::Lyrics(id, found) if id == self.song_id => self.lyrics = Some(found),
            Msg::Chords(id, found) if id == self.song_id => match found { Ok(c) => self.chords = Some(c), Err(e) => self.tell(e) },
            Msg::Invited(link) => {
                self.invited(&link);
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Msg::Karaoke(Err(e)) => { self.saved.tune.karaoke = false; self.player.tune.set(self.saved.tune); self.tell(e) }
            Msg::Karaoke(Ok(())) => {}
            Msg::Ended(token) => self.session.set_ended(token),
            Msg::Radio(id, Ok(songs)) if id == self.queue_id && self.saved.autoplay => {
                let more = yt::new_songs(&self.queue, songs);
                self.radio.extend(more.iter().map(|s| s.id.clone()));
                self.queue.extend(more)
            }
            // no internet just then: ask again while it's still the last song
            Msg::Radio(id, Err(_)) if id == self.queue_id && self.saved.autoplay && self.at + 1 == self.queue.len() && self.session.role != Some(Role::Guest) => {
                let video = self.queue[self.at].id.clone();
                self.work(move || { thread::sleep(Duration::from_secs(10)); Msg::Radio(id, yt::radio(&video)) })
            }
            Msg::Extra(id, what, result) if id == self.song_id => { if matches!(what, lyrics::Extra::Latin) { self.romanizer = None } match result {
                Err(e) => self.tell(e),
                Ok(lines) => {
                    if std::mem::take(&mut self.extra_pressed) && lines.iter().all(|l| l.text.is_empty()) { self.tell(match what { lyrics::Extra::Latin => "These lyrics are in Latin letters already", lyrics::Extra::Meaning => "These lyrics are in your language already" }) }
                    self.extras[what as usize] = Some(lines);
                }
            } }
            Msg::Sent(ids) => { for id in ids { self.saved.unsent.remove(&id); } self.keep() }
            Msg::Liked(id, Some(on)) if id == self.song_id && id != self.hearted => {
                let song = self.queue[self.at].id.clone();
                if self.saved.unsent.contains(&song) { return } // the account hasn't heard of it yet
                if if on { self.saved.likes.insert(song) } else { self.saved.likes.remove(&song) } { self.keep() }
            }
            Msg::Saved(song, result) => {
                self.downloading = false;
                // removed while it was on its way
                if self.saved.getting.front().is_none_or(|s| s.id != song.id) { store::delete_song(&song.id); return self.download_next() }
                match result {
                    // the rest waits for the next download or the next start
                    Err(e) if yt::passing(&e) => return self.tell(format!("Downloads are waiting. {e}")),
                    Ok(length) => self.saved.downloads.push((song, length)),
                    Err(e) => self.tell(format!("{} wasn't downloaded. {e}", song.title)),
                }
                self.saved.getting.pop_front();
                self.keep();
                if self.saved.getting.is_empty() && self.notice.is_none() { self.tell("Downloaded") }
                self.download_next();
            }
            Msg::Name(name) => self.account = name.filter(|_| account::signed_in()),
            Msg::Notice(text) => self.tell(text),
            Msg::Outputs(names) => self.settings.outputs = names,
            Msg::Key(e) => {
                use souvlaki::MediaControlEvent::*;
                match e {
                    Toggle => self.act(Act::Toggle),
                    Play => if !self.player.playing() { self.act(Act::Toggle) },
                    Pause | Stop => if self.player.playing() { self.act(Act::Toggle) },
                    Next => self.act(Act::Skip),
                    Previous => self.act(Act::Back),
                    SetPosition(to) => self.act(Act::Seek(to.0)),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn together(&mut self) {
        for ask in self.session.hear(self.wake()) {
            match ask {
                Ask::Follow { songs, now, turn } => self.follow(songs, now, turn),
                // enough songs for a day: nobody can fill this PC's memory
                Ask::Add { .. } if self.queue.len() >= 500 => {}
                Ask::Add { song, next, from } => { let text = format!("{from} added: {}", song.title); self.act(if next { Act::Next(song) } else { Act::Queue(song) }); self.tell(text) }
                Ask::Knock => if self.on_stage() { self.tell("Someone wants to listen along. Close the lyrics to let them in") } else { self.side = Some(Side::Together) },
            }
        }
        if self.session.role.is_none() { self.host_now = None; return }
        self.session.tell(&self.queue, self.at, self.loading || self.player.playing(), self.player.position());
        self.ctx.request_repaint_after(Duration::from_millis(250));
    }

    /// Asks for romanized and translated lyrics once they're wanted and on screen.
    fn ask_extras(&mut self, frame: &eframe::Frame) {
        if self.side != Some(Side::Lyrics) { return }
        if self.saved.chords && self.chords_for != self.song_id && !self.loading && self.player.loaded() {
            self.chords_for = self.song_id;
            let id = self.song_id;
            match self.player.whole() {
                Some(data) => self.work(move || Msg::Chords(id, chords::listen(data))),
                None => self.tell("No chords for mixes longer than 15 minutes"),
            }
        }
        let Some(Some(found)) = &self.lyrics else { return };
        let (id, lines) = (self.song_id, found.lines.clone());
        for (what, on) in [(lyrics::Extra::Latin, self.saved.romanize), (lyrics::Extra::Meaning, self.saved.translate)] {
            if !on || self.extras_for[what as usize] == id { continue }
            self.extras_for[what as usize] = id;
            if matches!(what, lyrics::Extra::Meaning) { let lines = lines.clone(); self.work(move || Msg::Extra(id, what, lyrics::meaning(&lines, &store::language()).map(|new| new.into_iter().map(|text| lyrics::Line { text, ..Default::default() }).collect()))); continue }
            if !lyrics::foreign_words(&lines) { self.receive(Msg::Extra(id, what, Ok(vec![Default::default(); lines.len()]))); continue }
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            match romanizer::Romanizer::open(frame, lines.clone(), move |r| { let _ = tx.send(Msg::Extra(id, what, r)); ctx.request_repaint() }) { Ok(r) => self.romanizer = Some(r), Err(e) => self.tell(e) }
        }
    }
}

impl eframe::App for App {
    // runs even while the window is minimized, so the next song still starts
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        while let Ok(m) = self.rx.try_recv() { self.receive(m) }
        let playing = self.player.playing();
        if let Err(e) = self.player.recover() {
            // YouTube's links to a long song last some hours: ask for new ones, but not over and over
            self.resume = Some(playing);
            if self.resumed.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) { self.load_again() } else { self.error = Some(e) }
        }
        // a guest waits for the host to move on
        if self.player.finished() && !self.session.listening() { if self.repeat { self.error = self.player.restart().err() } else { self.next_song() } }
        self.together();
        self.ask_extras(frame);
        if let (Some(m), Some(song)) = (&mut self.media, self.queue.get(self.at)) { m.show(self.song_id, song, self.length, self.player.playing(), self.player.position()) }
        if self.unsaved.is_some_and(|t| t.elapsed() > Duration::from_secs(1)) { self.unsaved = None; if let Err(e) = self.saved.save() { self.tell(e) } }
        if self.unsaved.is_some() || self.notice.is_some() { ctx.request_repaint_after(Duration::from_millis(500)) }
        // lyrics are always light on dark: they sit on the cover's colours
        let light = !self.on_stage() && match self.saved.theme { 1 => true, 2 => false, _ => ctx.system_theme() == Some(egui::Theme::Light) };
        let light = ctx.animate_value_with_time(egui::Id::unique("theme"), light as u8 as f32, ui::pace(0.35));
        if self.light != Some(light) { self.light = Some(light); ui::colors(ctx, light); ctx.request_repaint() }
        if self.player.playing() { ctx.request_repaint_after(Duration::from_millis(200)) }
    }

    fn clear_color(&self, look: &egui::Visuals) -> [f32; 4] { look.panel_fill.to_normalized_gamma_f32() }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.session.leave();
        if self.unsaved.is_some() { let _ = self.saved.save(); }
        // the goodbye goes out on its own thread
        thread::sleep(Duration::from_millis(150));
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.signing_in) && self.web.is_none() {
            self.side = None;
            match signin::SignIn::open(&*frame, ui::web_area(ui)) { Ok(w) => self.web = Some(w), Err(e) => self.tell(e) }
        }
        if self.web.as_ref().is_some_and(|w| w.done()) { self.web = None; self.ask_name(); self.send_likes(); self.fresh() }
        if ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Comma)) && self.web.is_none() { if self.settings.open { self.settings.open = false } else { self.open_settings() } }
        let typing = ui.ctx().memory(|m| m.focused().is_some());
        let key = ui.input_mut(|i| {
            if !typing && i.consume_key(Modifiers::NONE, Key::Space) { Some(Act::Toggle) }
            else if i.consume_key(Modifiers::CTRL, Key::ArrowRight) { Some(Act::Skip) }
            else if i.consume_key(Modifiers::CTRL, Key::ArrowLeft) { Some(Act::Back) }
            else if i.consume_key(Modifiers::ALT, Key::ArrowLeft) { Some(Act::Leave) }
            else if i.consume_key(Modifiers::ALT, Key::ArrowRight) { Some(Act::Forward) }
            else if i.consume_key(Modifiers::NONE, Key::F5) { Some(Act::Reload) }
            else { None }
        });
        if let Some(act) = key.or(self.window(ui)) { self.act(act) }
    }
}

fn shuffle<T>(list: &mut [T]) {
    // std's hasher is seeded at random: enough for a playlist, no extra library
    for i in (1..list.len()).rev() { list.swap(i, RandomState::new().hash_one(i) as usize % (i + 1)) }
}

fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == karaoke::FLAG) { if let Some(dir) = args.get(3) { karaoke::help(args[2] == "card", dir.into()); } return Ok(()) }
    // one Kasic at a time: two would write their settings, likes and downloads over each other's
    let link = args.get(1).and_then(|a| a.to_str()).filter(|l| session::invite(l).is_some());
    if invites::hand_over(link.unwrap_or("\n")) { return Ok(()) }
    let (say, links) = mpsc::channel();
    invites::listen(say);
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("the icon is built in");
    let window = egui::ViewportBuilder::default().with_title("Kasic").with_app_id("app.kasic.desktop").with_icon(icon)
        .with_inner_size([1180.0, 760.0]).with_min_inner_size([820.0, 480.0])
        .with_decorations(false); // ui.rs draws the window's own buttons, so the page reaches the top edge
    eframe::run_native("Kasic", eframe::NativeOptions { viewport: window, ..Default::default() }, Box::new(|cc| Ok(Box::new(App::new(cc, links)))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::Source;

    #[test] fn shuffle_keeps_every_song() {
        let mut list: Vec<u32> = (0..200).collect();
        super::shuffle(&mut list);
        assert_ne!(list, (0..200).collect::<Vec<_>>());
        list.sort();
        assert_eq!(list, (0..200).collect::<Vec<_>>());
    }

    fn song(id: &str) -> yt::Song { yt::Song { id: id.into(), title: id.into(), artist: String::new(), thumb: None } }
    fn app() -> App { App { queue: vec![song("a"), song("b")], song_id: 7, ids: 7, ..App::empty(&Default::default(), Default::default()) } }

    #[test] fn a_pressed_heart_stays() {
        let mut app = app();
        app.receive(Msg::Liked(7, Some(true)));
        assert!(app.saved.likes.contains("a"));
        app.act(Act::Like);
        app.receive(Msg::Liked(7, Some(true))); // asked before the press
        assert!(app.saved.likes.is_empty());
        app.song_id = 8;
        app.receive(Msg::Liked(8, Some(true)));
        assert!(app.saved.likes.contains("a"));
        // liked while signed out: the account's no only counts once it has heard of the like
        app.saved.unsent.insert("a".into());
        app.receive(Msg::Liked(8, Some(false)));
        assert!(app.saved.likes.contains("a"));
        app.receive(Msg::Sent(vec!["a".into()]));
        app.receive(Msg::Liked(8, Some(false)));
        assert!(app.saved.likes.is_empty());
    }

    #[test] fn a_removed_download_stays_away() {
        let mut app = app();
        app.saved.getting = vec![song("a"), song("b")].into();
        app.downloading = true;
        app.remove_downloads();
        app.receive(Msg::Saved(song("a"), Ok(Duration::from_secs(1)))); // was on its way
        assert!(app.saved.downloads.is_empty() && !app.downloading);
    }

    #[test] fn added_songs_go_before_the_radio() {
        let mut app = app();
        app.saved.autoplay = true;
        app.receive(Msg::Radio(app.queue_id, Ok(["r", "x"].map(song).into())));
        for add in [Act::Queue(song("c")), Act::Queue(song("x")), Act::Next(song("n"))] { app.act(add) }
        assert_eq!(app.queue.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a", "n", "b", "c", "x", "r", "x"]);
        assert_eq!(app.notice.as_ref().unwrap().0, "Plays next: n");
    }

    #[test] fn a_song_that_wont_play_is_skipped() {
        let mut app = app();
        app.queue = ["a", "b", "c", "d", "e"].map(song).into();
        let fail = |app: &mut App, why: &str| { let id = app.song_id; app.receive(Msg::Audio(id, Err(why.into()))) };
        // the internet or YouTube's bot check: every song would fail
        for why in [yt::OFFLINE, yt::BOT_CHECK] { fail(&mut app, why); assert!(app.at == 0 && app.error.is_some()) }
        for at in [1, 2] { fail(&mut app, "Blocked."); assert!(app.at == at && app.error.is_none()) }
        fail(&mut app, "Blocked."); // three in a row: something else is wrong
        assert!(app.at == 2 && app.error.is_some());
    }

    #[test] fn a_bot_check_keeps_the_waiting_downloads() {
        let mut app = app();
        app.saved.getting = vec![song("a"), song("b")].into();
        app.receive(Msg::Saved(song("a"), Err(yt::BOT_CHECK.into())));
        assert!(app.saved.getting.len() == 2 && !app.downloading);
        app.receive(Msg::Saved(song("a"), Err("Blocked.".into())));
        assert_eq!(app.saved.getting, [song("b")]);
    }

    #[test] fn a_guests_pause_outlasts_the_song() {
        let mut app = app();
        let songs = || vec![song("a"), song("b"), song("c")];
        let now = |index| Now { index, pos: 0.0, playing: true, at: 0 };
        (app.loading, app.hold) = (true, true);
        app.follow(songs(), now(1), None);
        assert!(app.hold && app.at == 1);
        app.follow(songs(), now(2), Some(true)); // the host pressed play: everyone plays
        assert!(!app.hold && app.at == 2);
        // it won't play here: the host's next message doesn't ask YouTube again, another song does
        for (why, again) in [("Blocked.", false), (yt::OFFLINE, true)] {
            let id = app.song_id;
            (app.loading, app.error) = (false, Some(why.into()));
            app.follow(songs(), now(2), None);
            assert_eq!(app.song_id != id, again);
        }
        (app.loading, app.error) = (false, Some("Blocked.".into()));
        app.follow(songs(), now(0), None);
        assert!(app.loading && app.error.is_none());
    }

    // These need the internet: `cargo test -- --ignored`
    const SONG: &str = "45cYwDMibGo";

    fn decodes_and_seeks(data: Vec<u8>, length: Duration) {
        assert!(length.as_secs() > 200);
        let mut s = crate::player::decode(data.into()).unwrap();
        let rate = s.sample_rate().get() as usize * s.channels().get() as usize;
        assert!(s.by_ref().take(rate * 5).any(|x| x.abs() > 0.01));
        for from_end in [10, 60, 20] {
            s.try_seek(length - Duration::from_secs(from_end)).unwrap();
        }
        let left = s.count() as f32 / rate as f32;
        assert!((17.0..23.0).contains(&left), "{left} s left after going to 20 s before the end");
    }

    #[test] #[ignore] fn live_song() {
        let (data, length) = yt::audio(SONG).unwrap();
        decodes_and_seeks(data, length);
    }

    /// An hour-long mix starts within seconds, and so does its middle and its end.
    #[test] #[ignore] fn live_mix() {
        let (crate::player::Sound::Long(p), length) = yt::sound("1v71YDMppkM").unwrap() else { panic!("not streamed") };
        for at in [0, 1800, length.as_secs() - 10] {
            let start = std::time::Instant::now();
            let s = p.clone().open(Duration::from_secs(at), Default::default(), Default::default()).unwrap();
            let rate = s.sample_rate().get() as usize * s.channels().get() as usize;
            let heard = s.take(rate * 20).filter(|x| x.abs() > 0.001).count();
            let long = if at + 20 > length.as_secs() { 5 } else { 15 };
            assert!(heard > rate * long && start.elapsed().as_secs() < 8, "at {at}: {heard} samples in {:?}", start.elapsed());
        }
    }

    /// Jumping in a mix, also twice at once, keeps it playing or paused as it was. Needs a sound output; silent.
    #[test] #[ignore] fn live_mix_jumps() {
        let mut p = crate::player::Player::default(); // its volume starts at 0
        p.load(yt::sound("1v71YDMppkM").unwrap().0, Duration::ZERO, true).unwrap();
        let settle = |p: &mut crate::player::Player| for _ in 0..80 { p.recover().unwrap(); if !p.waiting() { break } std::thread::sleep(Duration::from_millis(100)) };
        settle(&mut p);
        for to in [2727, 1118, 3357, 30] {
            let to = Duration::from_secs(to);
            p.seek(to); p.seek(to);
            assert!(p.playing() && !p.finished() && p.position() >= to);
            settle(&mut p);
            std::thread::sleep(Duration::from_millis(1200));
            let past = p.position().saturating_sub(to).as_secs_f32();
            assert!(p.playing() && !p.finished() && (0.8..2.5).contains(&past), "{to:?}: {past} s on");
        }
        p.toggle().unwrap();
        p.seek(Duration::from_secs(900));
        settle(&mut p);
        std::thread::sleep(Duration::from_millis(500));
        assert!(!p.playing() && !p.finished() && p.position() == Duration::from_secs(900));
    }

    #[test] #[ignore] fn live_song_in_pieces() {
        let (_, hls, length) = yt::links(SONG, &yt::visitor(false).unwrap()).unwrap();
        decodes_and_seeks(yt::pieces(&hls.unwrap()).unwrap(), length);
    }

    #[test] #[ignore] fn live_lyrics_radio_and_home() {
        let song = yt::Song { id: SONG.into(), title: "Come Together (2019 Mix)".into(), artist: "The Beatles".into(), thumb: None };
        assert!(crate::lyrics::fetch(&song, Duration::from_secs(258)).unwrap().synced());
        // the wrong video, so Unison has to find it by name, with word timing and both credits
        let song = yt::Song { title: "Blinding Lights".into(), artist: "The Weeknd".into(), ..song };
        let found = crate::lyrics::fetch(&song, Duration::from_secs(202)).unwrap();
        assert!(found.lines.iter().any(|l| l.words.len() > 2) && found.credit.len() == 2, "{:?}", found.credit);
        assert!(yt::radio(SONG).unwrap().len() > 10);
        let page = yt::open(&yt::Place::Search("eminem without me".into(), 0)).unwrap();
        let count = |p: &yt::Page| p.shelves.iter().flat_map(|s| &s.items).filter(|i| i.explicit && i.song().is_some()).count();
        assert!(count(&page) > 0 && count(&page.clone().clean()) == 0);
        assert!(!yt::open(&yt::Place::Browse(crate::HOME.into(), None)).unwrap().shelves.is_empty());
    }
}
