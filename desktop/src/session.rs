//! Listen together: the host tells the others what plays and where, through a small relay (relay/server.mjs);
//! everyone streams the song themselves. Speaks the same messages as the Android app's Session.kt, so phones and PCs mix.
use crate::yt::Song;
use regex::Regex;
use serde_json::{Value, json};
use std::{io::ErrorKind, sync::{LazyLock, mpsc}, thread, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use tungstenite::{Error, Message, protocol::{CloseFrame, frame::coding::CloseCode}, stream::MaybeTlsStream};

const RELAY: &str = "wss://kasic.kaye.my.id/session";
const SITE: &str = "https://kasic.kaye.my.id";
const RETRY: [u64; 5] = [1, 2, 4, 6, 8];
/// The part of a long queue that is sent: fixed blocks around the current song, so it changes once in 100 songs.
const BLOCK: usize = 100;
const DRIFT: f64 = 0.4;

macro_rules! re { ($name:ident, $re:expr) => { static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($re).unwrap()); } }
re!(WATCH, r"^https://www\.youtube\.com/watch\?v=([A-Za-z0-9_-]{11})$");
// exact hosts: other googleusercontent.com names serve files anyone can upload
re!(ART, r"^https://(i\.ytimg\.com|yt3\.ggpht\.com|(yt3|lh[3-6])\.googleusercontent\.com)/[!-\[\]-~]{0,300}$");
re!(TOKEN, r"(?:^|[#/=])([A-Za-z0-9_-]{22})$");

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role { Host, Guest }
#[derive(Clone)]
pub struct Person { pub id: i64, pub name: String }

/// What the host plays: `pos` seconds into song `index` at relay time `at` (ms).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now { pub index: usize, pub pos: f64, pub playing: bool, pub at: i64 }

/// What the session asks of the player.
pub enum Ask {
    /// guest: be where the host is; `turn` is set when the host pressed play or pause
    Follow { songs: Vec<Song>, now: Now, turn: Option<bool> },
    /// host: a guest picked a song
    Add { song: Song, next: bool, from: String },
    /// someone waits for the host's OK
    Knock,
}

enum Net { Text(Value), Offset(i64), Gone }

struct Line { say: mpsc::Sender<Option<String>>, hear: mpsc::Receiver<Net> }

#[derive(Default)]
pub struct Session {
    pub role: Option<Role>,
    /// the invite token, once in
    pub code: Option<String>,
    /// guest: knocked, no answer yet
    pub waiting_room: bool,
    pub guests: Vec<Person>,
    pub waiting: Vec<Person>,
    pub approve: bool,
    pub status: Option<String>,
    line: Option<Line>,
    /// relay clock minus this PC's, in ms
    offset: i64,
    /// the address that brings this PC back after a dropped connection
    come_back: Option<String>,
    join_url: String,
    join_token: String,
    /// sessions that are over: their links never work again
    ended: Vec<String>,
    tries: usize,
    retry_at: Option<Instant>,
    sent: Option<(Vec<String>, Now)>,
    got: Vec<Song>,
    host_playing: Option<bool>,
}

fn clock() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64 }

impl Session {
    pub fn link(&self) -> Option<String> { self.code.as_ref().map(|c| format!("{SITE}/join#{c}")) }
    /// Guest, and let in: songs picked here go to the host.
    pub fn listening(&self) -> bool { self.role == Some(Role::Guest) && self.code.is_some() }
    pub fn set_ended(&mut self, token: String) { self.ended.push(token) }
    pub fn is_ended(&self, token: &str) -> bool { self.ended.iter().any(|t| t == token) }

    pub fn host(&mut self, approve: bool, wake: impl Fn() + Send + 'static) {
        self.leave();
        self.approve = approve;
        self.enter(Role::Host, format!("{RELAY}?role=host&approve={}", approve as u8), wake);
    }

    pub fn join(&mut self, token: &str, name: &str, wake: impl Fn() + Send + 'static) {
        self.leave();
        (self.join_token, self.join_url) = (token.into(), format!("{RELAY}?code={token}&name={}", crate::http2::encode(name)));
        self.enter(Role::Guest, self.join_url.clone(), wake);
    }

    fn enter(&mut self, role: Role, url: String, wake: impl Fn() + Send + 'static) {
        (self.role, self.status) = (Some(role), Some("Connecting…".into()));
        self.line = Some(connect(url, wake));
    }

    pub fn leave(&mut self) { self.reset(); self.status = None }

    fn reset(&mut self) {
        // None says goodbye: the relay ends the session at once instead of waiting for this PC to come back
        if let Some(l) = self.line.take() { let _ = l.say.send(None); }
        if self.role == Some(Role::Host) { self.ended.extend(self.code.take()) }
        *self = Session { approve: self.approve, ended: std::mem::take(&mut self.ended), status: self.status.take(), ..Default::default() };
    }

    fn say(&self, v: Value) { if let Some(l) = &self.line { let _ = l.say.send(Some(v.to_string())); } }
    pub fn set_approve(&mut self, on: bool) { self.approve = on; self.say(json!({"t": "approve", "on": on})) }
    pub fn admit(&self, id: i64, ok: bool) { self.say(json!({"t": "admit", "id": id, "ok": ok})) }
    /// The relay asks before letting anyone in from now on: so does this side, or coming back after a lost connection would undo it.
    pub fn remove(&mut self, id: i64) { self.approve = true; self.say(json!({"t": "kick", "id": id})) }
    pub fn add(&self, song: &Song, next: bool) { self.say(json!({"t": "add", "next": next, "item": item(song)})) }

    /// Reads what came in, and reconnects when it's time. Call often.
    pub fn hear(&mut self, wake: impl Fn() + Send + 'static) -> Vec<Ask> {
        let mut asks = vec![];
        while let Some(m) = self.line.as_ref().and_then(|l| l.hear.try_recv().ok()) {
            match m { Net::Offset(o) => self.offset = o, Net::Gone => self.dropped(), Net::Text(v) => asks.extend(self.handle(&v)) }
        }
        if self.retry_at.is_some_and(|t| t <= Instant::now()) {
            self.retry_at = None;
            if let Some(url) = self.come_back.clone() { self.line = Some(connect(url, wake)) }
        }
        asks
    }

    /// The connection went away without a goodbye: come back if this PC was in, for as long as the relay keeps the session (30 s).
    fn dropped(&mut self) {
        self.line = None;
        if self.come_back.is_some() && self.tries < RETRY.len() {
            self.status = Some("Connection lost. Coming back…".into());
            self.retry_at = Some(Instant::now() + Duration::from_secs(RETRY[self.tries]));
            self.tries += 1;
        } else {
            let was_in = self.come_back.is_some();
            self.reset();
            self.status = Some(if was_in { "The connection to the session was lost." } else { "Couldn't reach the session. Check your connection and try again in a minute." }.into());
        }
    }

    fn handle(&mut self, m: &Value) -> Option<Ask> {
        match m["t"].as_str()? {
            "hello" => {
                let token = m["code"].as_str()?.to_string();
                (self.waiting_room, self.status, self.tries, self.sent) = (false, None, 0, None); // after coming back, send everything again
                self.come_back = if self.role == Some(Role::Guest) { m["ticket"].as_str().map(|t| format!("{}&ticket={t}", self.join_url)) }
                    else { m["secret"].as_str().map(|s| format!("{RELAY}?role=host&resume={token}&secret={s}")) };
                self.code = Some(token);
                // changed while the connection was away: the relay still has the old answer
                if self.role == Some(Role::Host) { self.set_approve(self.approve) }
            }
            "waiting" => (self.code, self.waiting_room, self.status, self.tries, self.come_back) = (None, true, None, 0, Some(self.join_url.clone())),
            "roster" => {
                let people = |v: &Value| v.as_array().into_iter().flatten().filter_map(|p| Some(Person { id: p["id"].as_i64()?, name: p["name"].as_str()?.into() })).collect::<Vec<_>>();
                let before = self.waiting.len();
                (self.guests, self.waiting) = (people(&m["guests"]), people(&m["waiting"]));
                self.approve = m["approve"].as_bool().unwrap_or(self.approve);
                if self.waiting.len() > before { return Some(Ask::Knock) }
            }
            "error" => {
                if self.role == Some(Role::Guest) && m["gone"] == true { self.ended.push(self.join_token.clone()) }
                self.reset();
                self.status = m["m"].as_str().map(Into::into);
            }
            "end" => { self.ended.push(self.join_token.clone()); self.reset(); self.status = Some("The host ended the session.".into()) }
            "state" if self.listening() => {
                if let Some(a) = m["items"].as_array() { self.got = a.iter().filter_map(song).collect() }
                if self.got.is_empty() { return None }
                let now = Now { index: (m["index"].as_u64().unwrap_or(0) as usize).min(self.got.len() - 1), pos: m["pos"].as_f64()? / 1000.0, playing: m["playing"] == true, at: m["at"].as_f64()? as i64 };
                // only when the host's own play/pause changes: a guest who paused here stays paused
                let turn = (self.host_playing != Some(now.playing)).then_some(now.playing);
                self.host_playing = Some(now.playing);
                return Some(Ask::Follow { songs: self.got.clone(), now, turn });
            }
            "add" if self.role == Some(Role::Host) => {
                let from = m["from"].as_str().filter(|f| !f.trim().is_empty()).unwrap_or("A listener").into();
                return Some(Ask::Add { song: song(&m["item"])?, next: m["next"] == true, from });
            }
            _ => {}
        }
        None
    }

    /// Where the host is by now, in seconds.
    pub fn expected(&self, n: Now) -> f64 { expected(n, clock() + self.offset) }

    /// Host: tells the others when something changed, and every 5 seconds anyway.
    pub fn tell(&mut self, queue: &[Song], at: usize, playing: bool, pos: Duration) {
        if self.role != Some(Role::Host) || self.code.is_none() || self.line.is_none() || queue.is_empty() { return }
        let from = at / BLOCK * BLOCK;
        let block = &queue[from..queue.len().min(from + BLOCK)];
        let now = Now { index: at - from, pos: pos.as_secs_f64(), playing, at: clock() + self.offset };
        let same_queue = self.sent.as_ref().is_some_and(|(ids, _)| ids.len() == block.len() && ids.iter().zip(block).all(|(a, b)| *a == b.id));
        if same_queue && self.sent.as_ref().is_some_and(|(_, last)| !changed(*last, now)) { return }
        let mut m = json!({"t": "state", "index": now.index, "pos": (now.pos * 1000.0) as i64, "playing": playing, "at": now.at});
        if !same_queue { m["items"] = block.iter().map(item).collect() }
        self.say(m);
        self.sent = Some((block.iter().map(|s| s.id.clone()).collect(), now));
    }
}

fn expected(n: Now, now: i64) -> f64 { if n.playing && n.at > 0 { n.pos + (now - n.at).max(0) as f64 / 1000.0 } else { n.pos } }
fn changed(last: Now, now: Now) -> bool {
    now.index != last.index || now.playing != last.playing || (now.pos - expected(last, now.at)).abs() > 1.0 || now.at - last.at >= 5000
}
/// Whether a guest is far enough from the host to jump.
pub fn drifted(mine: f64, host: f64) -> bool { (mine - host).abs() > DRIFT }

/// At most 300 bytes and no control characters, so a full block of songs always fits the relay's 256 KiB.
fn short(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().filter(|c| !c.is_control()) { if out.len() + c.len_utf8() > 300 { break } out.push(c) }
    out
}

fn item(s: &Song) -> Value { json!({"url": format!("https://www.youtube.com/watch?v={}", s.id), "title": short(&s.title), "artist": short(&s.artist), "thumb": s.thumb.as_deref().filter(|t| ART.is_match(t)).unwrap_or("")}) }

/// A song from another person: only a YouTube watch link plays, and art only from YouTube's image hosts,
/// so nobody can make this PC call a server of their choosing.
fn song(o: &Value) -> Option<Song> {
    let words = |k: &str| short(o[k].as_str().unwrap_or(""));
    Some(Song { id: WATCH.captures(o["url"].as_str()?)?[1].into(), title: words("title"), artist: words("artist"), thumb: o["thumb"].as_str().filter(|t| ART.is_match(t)).map(Into::into) })
}

/// The invite token in a pasted link (https://…/join#TOKEN or kasic://join/TOKEN), or on its own.
pub fn invite(text: &str) -> Option<String> { Some(TOKEN.captures(text.trim())?[1].into()) }


/// Asks the relay whether an invite's session is over. False too when there's no answer.
pub fn over(token: &str) -> bool {
    let Ok((mut ws, _)) = tungstenite::connect(format!("{RELAY}?peek={token}")) else { return false };
    ws.read().ok().and_then(|m| serde_json::from_str::<Value>(m.to_text().ok()?).ok()).is_some_and(|v| v["open"] == false)
}

/// One connection on its own thread. The clock is measured here, where nothing makes the answers wait.
fn connect(url: String, wake: impl Fn() + Send + 'static) -> Line {
    let (say, orders) = mpsc::channel::<Option<String>>();
    let (tell, hear) = mpsc::channel();
    thread::spawn(move || {
        let tell = |n| { let ok = tell.send(n).is_ok(); wake(); ok };
        let Ok((mut ws, _)) = tungstenite::connect(&url) else { tell(Net::Gone); return };
        // short waits for reading, so sending gets its turn
        let wait = Some(Duration::from_millis(50));
        let _ = match ws.get_ref() { MaybeTlsStream::NativeTls(t) => t.get_ref().set_read_timeout(wait), MaybeTlsStream::Plain(t) => t.set_read_timeout(wait), _ => Ok(()) };
        let (mut asked, mut heard) = (None::<Instant>, Instant::now());
        loop {
            if asked.is_none_or(|t| t.elapsed() > Duration::from_secs(15)) {
                asked = Some(Instant::now());
                if ws.send(Message::text(json!({"t": "ping", "c": clock()}).to_string())).is_err() { break }
            }
            match orders.try_recv() {
                Ok(Some(text)) => if ws.send(Message::text(text)).is_err() { break },
                // left, or this connection was replaced
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    let _ = ws.close(Some(CloseFrame { code: CloseCode::Normal, reason: "".into() }));
                    for _ in 0..20 { if matches!(ws.read(), Err(Error::ConnectionClosed | Error::AlreadyClosed)) { break } }
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
            match ws.read() {
                Ok(Message::Text(t)) => {
                    heard = Instant::now();
                    let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
                    let news = if v["t"] == "pong" {
                        let (sent, back) = (v["c"].as_i64().unwrap_or(0), clock());
                        Net::Offset(v["s"].as_i64().unwrap_or(back) + (back - sent) / 2 - back)
                    } else { Net::Text(v) };
                    if !tell(news) { return }
                }
                Ok(Message::Close(_)) => break,
                Ok(_) => heard = Instant::now(),
                Err(Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => if heard.elapsed() > Duration::from_secs(45) { break },
                Err(_) => break,
            }
        }
        tell(Net::Gone);
    });
    Line { say, hear }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn removing_someone_closes_the_door() {
        let mut s = Session { approve: false, ..Default::default() };
        s.remove(1);
        assert!(s.approve);
    }
    const T: &str = "AbCdEfGhIjKlMnOpQrSt_-";
    #[test] fn invites() {
        for ok in [format!("{SITE}/join#{T}"), format!("kasic://join/{T}"), format!(" {T}\n")] { assert_eq!(invite(&ok).as_deref(), Some(T), "{ok}") }
        for bad in ["", "https://kasic.kaye.my.id/join", "hello there"] { assert_eq!(invite(bad), None) }
        assert_eq!(crate::http2::encode("Bu Édi&x"), "Bu%20%C3%89di%26x");
    }
    #[test] fn only_youtube_from_others() {
        let s = |url: &str, thumb: &str| song(&json!({"url": url, "title": "t", "artist": "a", "thumb": thumb}));
        let good = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
        assert_eq!(s(good, "https://i.ytimg.com/vi/x/a.jpg").unwrap().thumb.unwrap(), "https://i.ytimg.com/vi/x/a.jpg");
        for bad in ["https://evil.example/a.jpg", "https://i.ytimg.com.evil.example/a.jpg", "https://i.ytimg.com\\@evil.example/", "http://i.ytimg.com/a"] { assert_eq!(s(good, bad).unwrap().thumb, None, "{bad}") }
        for bad in ["https://evil.example/watch?v=dQw4w9WgXcQ", "https://www.youtube.com/watch?v=dQw4w9WgXcQ&x=1", "file:///c:/x"] { assert!(s(bad, "").is_none()) }
        let mine = Song { id: "dQw4w9WgXcQ".into(), title: "t".into(), artist: "a".into(), thumb: None };
        assert_eq!(song(&item(&mine)), Some(mine));
    }
    #[test] fn a_full_block_fits_the_relay() {
        let nasty = Song { id: "dQw4w9WgXcQ".into(), title: "\"\u{1}".repeat(400), artist: "😀".repeat(400), thumb: Some(format!("https://i.ytimg.com/{}", "\"".repeat(400))) };
        assert!(serde_json::to_string(&vec![item(&nasty); BLOCK]).unwrap().len() < 200_000);
        let back = song(&item(&nasty)).unwrap();
        assert!(back.title.len() == 300 && back.artist.len() == 300 && back.thumb.is_none());
    }
    #[test] fn keeps_time() {
        let n = Now { index: 0, pos: 10.0, playing: true, at: 1000 };
        assert_eq!((expected(n, 3000), expected(Now { playing: false, ..n }, 3000), expected(n, 500)), (12.0, 10.0, 10.0));
        assert!(!changed(n, Now { pos: 12.1, at: 3000, ..n }) && changed(n, Now { pos: 15.0, at: 3000, ..n }) && changed(n, Now { pos: 15.0, at: 6000, ..n }));
        assert!(drifted(1.0, 1.5) && !drifted(1.0, 1.3));
    }
    #[test] fn guest_follows() {
        let mut s = Session { role: Some(Role::Guest), join_token: T.into(), join_url: "u".into(), ..Default::default() };
        assert!(s.handle(&json!({"t": "waiting"})).is_none() && s.waiting_room && !s.listening());
        s.handle(&json!({"t": "hello", "code": T, "ticket": "k"}));
        assert!(s.listening() && s.come_back.as_deref() == Some("u&ticket=k"));
        let state = json!({"t": "state", "index": 9, "pos": 1500, "playing": true, "at": 5, "items": [{"url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ"}]});
        let Some(Ask::Follow { songs, now, turn }) = s.handle(&state) else { panic!() };
        assert_eq!((songs.len(), now.index, now.pos, turn), (1, 0, 1.5, Some(true)));
        // the same again: the queue is remembered, and play isn't pressed twice
        assert!(matches!(s.handle(&json!({"t": "state", "index": 0, "pos": 1, "playing": true, "at": 5})), Some(Ask::Follow { turn: None, .. })));
        s.handle(&json!({"t": "end"}));
        assert!(s.role.is_none() && s.is_ended(T));
    }
    /// Two PCs through the real relay: knock, let in, play, pick a song, end.
    #[test] #[ignore] fn live_session() {
        let (mut host, mut guest) = (Session::default(), Session::default());
        fn until(s: &mut Session, what: &str, mut done: impl FnMut(&Session, &[Ask]) -> bool) {
            for _ in 0..100 { let asks = s.hear(|| {}); if done(s, &asks) { return } thread::sleep(Duration::from_millis(100)) }
            panic!("{what}: {:?}", s.status);
        }
        host.host(true, || {});
        until(&mut host, "open", |s, _| s.code.is_some());
        let song = Song { id: "dQw4w9WgXcQ".into(), title: "Söng".into(), artist: "A".into(), thumb: None };
        host.tell(std::slice::from_ref(&song), 0, true, Duration::from_secs(30));
        let token = invite(&host.link().unwrap()).unwrap();
        assert!(!over(&token));
        guest.join(&token, "Tést & Co", || {});
        until(&mut guest, "knock", |s, _| s.waiting_room);
        until(&mut host, "hear the knock", |_, a| a.iter().any(|a| matches!(a, Ask::Knock)));
        assert_eq!(host.waiting[0].name, "Tést & Co");
        host.admit(host.waiting[0].id, true);
        until(&mut guest, "follow", |s, a| a.iter().any(|a| matches!(a, Ask::Follow { songs, now, .. } if songs[0] == song && (30.0..40.0).contains(&s.expected(*now)))));
        guest.add(&song, true);
        until(&mut host, "add", |_, a| a.iter().any(|a| matches!(a, Ask::Add { next: true, from, .. } if from == "Tést & Co")));
        host.leave();
        until(&mut guest, "end", |s, _| s.role.is_none() && s.is_ended(&token));
        assert!(over(&token));
        guest.join(&token, "again", || {});
        until(&mut guest, "refused", |s, _| s.role.is_none());
        assert!(guest.status.as_deref().unwrap().contains("ended"));
    }
}
