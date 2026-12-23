//! Lyrics from open sources, best first: Unison, LRCLIB, then YouTube Music's own tab. Ported from the Android app's Lyrics.kt.
use crate::{http2, store, yt::{self, HTTP, Song}};
use regex::Regex;
use serde_json::{Value, json};
use std::{hash::{DefaultHasher, Hash, Hasher}, sync::LazyLock, time::Duration};
use windows_sys::Win32::Globalization::{NormalizationKC, NormalizeString};

/// `at` is when the line starts; None when the lyrics have no timing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub at: Option<Duration>, pub text: String,
    /// when each word is sung (from, to) and the byte of `text` it ends at; a guess when the source only times lines
    pub words: Vec<(Duration, Duration, usize)>,
}

impl Line {
    /// Where the singer is: everything before byte `.0` is sung, and `.2` (0 to 1) of what's between `.0` and `.1`.
    /// Lines without word timing light up whole.
    pub fn sung(&self, now: Duration) -> (usize, usize, f32) {
        let mut start = 0;
        for &(from, to, end) in &self.words {
            if now < from { return (start, start, 0.0) }
            if now < to { return (start, end, (now - from).as_secs_f32() / (to - from).as_secs_f32()) }
            start = end;
        }
        (self.text.len(), self.text.len(), 1.0)
    }

    /// The byte of the text that's sung at `when`.
    pub fn place(&self, when: Duration) -> usize { let (from, to, part) = self.sung(when); from + ((to - from) as f32 * part) as usize }

    /// This line in other letters, each word sung while its original is. `marks`: ends in this text, and in the new one.
    pub fn respelled(&self, text: &str, marks: &[(usize, usize)]) -> Line {
        let when = |byte: usize, begins: bool| {
            let mut start = 0;
            for &(from, to, end) in &self.words {
                if byte < end || !begins && byte == end { return from + to.saturating_sub(from).mul_f32(byte.saturating_sub(start) as f32 / (end - start).max(1) as f32) }
                start = end;
            }
            self.words.last().map_or(Duration::ZERO, |w| w.1)
        };
        let (mut here, mut there, mut words) = (0, 0, vec![]);
        for &(old, new) in marks.iter().filter(|_| !self.words.is_empty()) {
            if old < here || new <= there || !text.is_char_boundary(new) { continue }
            let from = when(here, true);
            words.push((from, when(old, false).max(from), new));
            (here, there) = (old, new);
        }
        Line { at: self.at, text: text.into(), words }
    }
}
#[derive(Clone, Debug)]
pub struct Lyrics {
    pub lines: Vec<Line>,
    /// what to show under the lyrics, with links
    pub credit: Vec<(String, String)>,
}

impl Lyrics {
    pub fn synced(&self) -> bool { self.lines.first().is_some_and(|l| l.at.is_some()) }
}

/// Where a source only times lines, their letters fill in evenly, at the pace of this song.
fn guess_words(lines: &mut [Line], length: Duration) {
    let starts: Vec<_> = lines.iter().filter_map(|l| l.at).chain([length]).collect();
    if starts.len() != lines.len() + 1 { return }
    let letters = |l: &Line| l.text.chars().filter(|c| !c.is_whitespace()).count() as u32;
    // singers breathe before the next line
    let gap = |i: usize| starts[i + 1].saturating_sub(starts[i]).mul_f32(0.9);
    let mut paces: Vec<_> = lines.iter().enumerate().filter(|(_, l)| letters(l) > 0).map(|(i, l)| gap(i) / letters(l)).collect();
    paces.sort();
    let Some(usual) = paces.get(paces.len() / 2) else { return };
    for (i, l) in lines.iter_mut().enumerate().filter(|(_, l)| l.words.is_empty() && letters(l) > 0) {
        // a line before a long rest isn't stretched over it
        let each = (gap(i) / letters(l)).min(usual.mul_f32(1.3));
        l.words = l.text.char_indices().filter(|(_, c)| !c.is_whitespace()).zip(0..).map(|((at, c), n)| (starts[i] + each * n, starts[i] + each * (n + 1), at + c.len_utf8())).collect();
    }
}

pub fn fetch(song: &Song, length: Duration) -> Option<Lyrics> {
    let mut words = None;
    let tries: [&dyn Fn() -> Option<Lyrics>; 3] = [&|| unison(song, length), &|| lrclib(song, length), &|| youtube(song)];
    for t in tries {
        let Some(mut l) = t().filter(|l| !l.lines.is_empty()) else { continue };
        for line in &mut l.lines { line.text = real_kanji(&line.text) }
        if l.synced() { guess_words(&mut l.lines, length); return Some(l) }
        words = words.or(Some(l)); // keep looking for timed lyrics, but remember the words
    }
    words
}

#[derive(Clone, Copy, Debug)]
pub enum Extra { Latin, Meaning }

/// Each line in `lang`; empty where that adds nothing. Asked for once per song, then kept on this PC.
pub fn meaning(lines: &[Line], lang: &str) -> Result<Vec<String>, String> {
    let mut hash = DefaultHasher::new();
    lang.hash(&mut hash);
    for l in lines { l.text.hash(&mut hash) }
    let key = format!("{:016x}", hash.finish());
    if let Some(kept) = store::read_extra(&key).filter(|k| k.len() == lines.len()) { return Ok(kept) }
    let (new, whole) = unison_meaning(lines, lang).map_or_else(|| google(lines, lang), |new| Ok((new, true)))?;
    if whole && new.iter().any(|l| !l.is_empty()) { store::write_extra(&key, &new) }
    Ok(new)
}

/// Whether romanizing adds anything.
pub fn foreign_words(lines: &[Line]) -> bool { lines.iter().any(|l| l.text.chars().any(foreign)) }

/// A letter that isn't Latin.
fn foreign(c: char) -> bool { c.is_alphabetic() && !matches!(c, '\0'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' | '\u{ff21}'..='\u{ff5a}') }

fn unison_meaning(lines: &[Line], lang: &str) -> Option<Vec<String>> {
    let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    let reply: Value = HTTP.post("https://unison.betterlyrics.org/translate").header("User-Agent", "Kasic/0.1").send_json(json!({"lines": texts, "to": lang})).ok()?.body_mut().read_json().ok()?;
    meanings(&reply, lines)
}

/// None when the answer doesn't have a line for each of ours.
fn meanings(reply: &Value, lines: &[Line]) -> Option<Vec<String>> {
    let new = reply["lines"].as_array().filter(|n| n.len() == lines.len())?;
    Some(new.iter().map(|n| n["translation"].as_str().unwrap_or("").trim()).zip(lines).map(|(n, l)| if n.to_lowercase() == l.text.trim().to_lowercase() { "" } else { n }.into()).collect())
}

/// Also tells whether every line got its answer.
fn google(lines: &[Line], lang: &str) -> Result<(Vec<String>, bool), String> {
    let (mut out, mut whole) = (vec![String::new(); lines.len()], true);
    let full: Vec<usize> = (0..lines.len()).filter(|&i| !lines[i].text.trim().is_empty()).collect();
    // it takes a few thousand letters at a time
    for some in full.chunks(40) {
        let text = some.iter().map(|&i| lines[i].text.as_str()).collect::<Vec<_>>().join("\n");
        let path = format!("/translate_a/single?client=gtx&sl=auto&dt=t&tl={}", http2::encode(lang));
        let reply: Value = match http2::post("translate.googleapis.com", &path, &format!("q={}", http2::encode(&text))) {
            Some((429, _)) => return Err("Google Translate wants a break. Try again in a while".into()),
            Some((200, body)) => serde_json::from_slice(&body).ok(),
            _ => None,
        }.ok_or("Couldn't reach Google Translate")?;
        if reply[2] == lang { continue }
        let Some(cut) = cut(&reply, some.len()) else { whole = false; continue };
        for (&i, new) in some.iter().zip(cut) {
            if new.to_lowercase() != lines[i].text.trim().to_lowercase() { out[i] = new }
        }
    }
    Ok((out, whole))
}

/// Google's answer cut back into lines; None when the lines don't add up, rather than words under the wrong line.
fn cut(reply: &Value, count: usize) -> Option<Vec<String>> {
    let all: String = reply[0].as_array().into_iter().flatten().filter_map(|s| s[0].as_str()).collect();
    Some(all.split('\n').map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>()).filter(|l| l.len() == count)
}

/// Some lyrics are typed with radicals that only look like the kanji (U+2F47 for 日), which translators misread.
/// Both take three bytes, so the word timing still fits.
fn real_kanji(text: &str) -> String {
    text.chars().map(|c| {
        if !('\u{2f00}'..='\u{2fd5}').contains(&c) { return c }
        let mut to = [0u16; 4];
        // SAFETY: one character in, and the room for the answer is as long as said
        let n = unsafe { NormalizeString(NormalizationKC, &(c as u16), 1, to.as_mut_ptr(), to.len() as i32) };
        if n == 1 { char::from_u32(to[0] as u32).unwrap_or(c) } else { c }
    }).collect()
}

fn get(url: &str, query: &[(&str, &str)]) -> Option<Value> {
    HTTP.get(url).query_pairs(query.iter().copied()).header("User-Agent", "Kasic/0.1").call().ok()?.body_mut().read_json().ok()
}

fn unison(song: &Song, length: Duration) -> Option<Lyrics> {
    let (title, artist, secs) = (bare_title(&song.title), main_artist(&song.artist), length.as_secs().to_string());
    // with an id it ignores the names, so a song known under another video needs a second look
    let ask = |query: &[(&str, &str)]| get("https://unison.betterlyrics.org/lyrics", query).filter(|r| r["data"]["lyrics"].is_string());
    let reply = ask(&[("v", &song.id)]).or_else(|| if title.is_empty() || artist.is_empty() || length.is_zero() { None } else { ask(&[("song", &title), ("artist", &artist), ("duration", &secs)]) })?;
    let data = &reply["data"];
    let text = data["lyrics"].as_str()?;
    let lines = match data["format"].as_str() { Some("ttml") => parse_ttml(text), Some("lrc") => parse_lrc(text), _ => untimed(text) };
    // Unison asks apps to name and link both the song's page and whoever submitted it
    let mut credit = vec![("Lyrics from Unison".into(), format!("https://unison.betterlyrics.org/song/{}", data["videoId"].as_str().unwrap_or(&song.id)))];
    if let (Some(name), Some(key)) = (data["submitter"]["displayName"].as_str(), data["submitter"]["keyId"].as_str()) {
        credit.push((format!("submitted by {name}"), format!("https://unison.betterlyrics.org/curator/{key}")));
    }
    Some(Lyrics { lines, credit })
}

fn lrclib(song: &Song, length: Duration) -> Option<Lyrics> {
    let (title, artist) = (bare_title(&song.title), main_artist(&song.artist));
    if title.is_empty() { return None }
    let mut query = vec![("track_name", title.as_str())];
    if !artist.is_empty() { query.push(("artist_name", &artist)) }
    let reply = get("https://lrclib.net/api/search", &query)?;
    Some(Lyrics { lines: pick(reply.as_array()?, length)?, credit: vec![("Lyrics from LRCLIB".into(), "https://lrclib.net".into())] })
}

/// The lines of the hit that fits a song this long.
fn pick(hits: &[Value], length: Duration) -> Option<Vec<Line>> {
    let timed = |h: &&Value| h["syncedLyrics"].as_str().is_some_and(|s| !s.trim().is_empty());
    // names alone can match a cover or a remix, so prefer a hit as long as this song
    let close: Vec<&Value> = hits.iter().filter(|h| length.is_zero() || (h["duration"].as_f64().unwrap_or(0.0) - length.as_secs_f64()).abs() <= 3.0).collect();
    let Some(best) = agreed(&close).or(close.first().copied()) else {
        // another length is another version: its words fit, its timing doesn't
        let words = parse_lrc(hits.iter().find(timed)?["syncedLyrics"].as_str()?);
        return Some(words.into_iter().map(|l| Line { at: None, ..l }).collect());
    };
    Some(if timed(&best) { parse_lrc(best["syncedLyrics"].as_str()?) } else { untimed(best["plainLyrics"].as_str()?) })
}

/// The timing most uploads share: some carry the album version's times under an acoustic one's name.
fn agreed<'a>(hits: &[&'a Value]) -> Option<&'a Value> {
    let ends: Vec<_> = hits.iter().filter_map(|h| {
        let lines = parse_lrc(h["syncedLyrics"].as_str()?);
        let mut sung = lines.iter().filter(|l| !l.text.trim().is_empty()).filter_map(|l| l.at);
        let first = sung.next()?;
        Some((*h, first, sung.next_back().unwrap_or(first)))
    }).collect();
    let near = |a: Duration, b: Duration| a.abs_diff(b).as_secs_f32() < 1.0;
    // the last of equals wins, so from the back: LRCLIB's own order decides
    ends.iter().rev().max_by_key(|a| ends.iter().filter(|b| near(a.1, b.1) && near(a.2, b.2)).count()).map(|e| e.0)
}

fn youtube(song: &Song) -> Option<Lyrics> { Some(Lyrics { lines: untimed(&yt::lyrics(&song.id)?), credit: vec![("Lyrics from YouTube Music".into(), format!("https://music.youtube.com/watch?v={}", song.id))] }) }

fn untimed(text: &str) -> Vec<Line> { text.lines().map(|l| Line { text: l.into(), ..Default::default() }).collect() }

macro_rules! re { ($name:ident, $re:expr) => { static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($re).unwrap()); } }
re!(FEATURING, r"(?i)\s*[(\[](feat|ft|with|prod)\.?\s[^)\]]*[)\]]");
re!(EDITION, r"(?i)\s*[-–(\[]\s*[^-–()\[\]]*(remaster|version|edit|mix|live|mono|stereo|deluxe|from )[^)\]]*[)\]]?\s*$");
re!(ARTISTS, r"(?i)\s*(,|&| x | feat\.? | ft\.? | dan )\s*");
re!(STAMP, r"^\[(\d+):(\d+(?:\.\d+)?)\]\s?(.*)$");
re!(TTML_LINE, r#"(?s)<p\b[^>]*\bbegin="([^"]+)"[^>]*>(.*?)</p>"#);
re!(TTML_WORD, r#"<span\b[^>]*\bbegin="([^"]+)"[^>]*\bend="([^"]+)"[^>]*>([^<]+)</span>"#);
re!(TAG, r"<[^>]+>");
re!(CHAR_CODE, r"&#(?:(\d{1,7})|[xX]([0-9a-fA-F]{1,6}));");

fn bare_title(t: &str) -> String { EDITION.replace(&FEATURING.replace_all(t, ""), "").trim().into() }
fn main_artist(a: &str) -> String { ARTISTS.split(a).next().unwrap_or("").trim().into() }

fn parse_lrc(text: &str) -> Vec<Line> {
    text.lines().filter_map(|l| {
        let c = STAMP.captures(l.trim())?;
        Some(Line { at: clock(&format!("{}:{}", &c[1], &c[2])), text: c[3].into(), words: vec![] })
    }).collect()
}

fn parse_ttml(text: &str) -> Vec<Line> {
    TTML_LINE.captures_iter(text).filter_map(|c| {
        let text = words_of(&c[2]);
        let mut done = 0;
        let words = TTML_WORD.captures_iter(&c[2]).filter_map(|w| {
            let word = words_of(&w[3]);
            done += text[done..].find(&word)? + word.len();
            Some((clock(&w[1])?, clock(&w[2])?, done))
        }).collect();
        Some(Line { at: Some(clock(&c[1])?), text, words })
    }).collect()
}

/// Markup out, single spaces.
fn words_of(xml: &str) -> String {
    let text = TAG.replace_all(xml, "");
    CHAR_CODE.replace_all(&text, |c: &regex::Captures| c.get(1).map_or_else(|| u32::from_str_radix(&c[2], 16), |n| n.as_str().parse()).ok().and_then(char::from_u32).map_or(String::new(), Into::into))
        .replace("&apos;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
        .split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "12.3s", "1:02.5", "00:01:02.500"
fn clock(t: &str) -> Option<Duration> {
    let secs = t.trim_end_matches('s').split(':').try_fold(0.0, |acc, p| Some(acc * 60.0 + p.parse::<f64>().ok()?))?;
    Duration::try_from_secs_f64(secs).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn titles() {
        assert_eq!(bare_title("Come Together (2019 Mix)"), "Come Together");
        assert_eq!(bare_title("Song (feat. Someone) - Remastered 2011"), "Song");
        assert_eq!(main_artist("Queen & David Bowie"), "Queen");
    }
    #[test] fn word_by_word() {
        let l = &parse_ttml(r#"<p begin="1s" end="4s"><span begin="1s" end="2s">Hé</span> <span begin="2s" end="4s">there</span></p>"#)[0];
        let sung = |ms| l.sung(Duration::from_millis(ms));
        assert_eq!([sung(0), sung(1500), sung(2000), sung(3000), sung(9000)], [(0, 0, 0.0), (0, 3, 0.5), (3, 9, 0.0), (3, 9, 0.5), (9, 9, 1.0)]);
        assert_eq!(untimed("a b")[0].sung(Duration::ZERO), (3, 3, 1.0));
    }
    #[test] fn latin_letters_follow_the_singer() {
        let secs = Duration::from_secs;
        // 君が is sung in 2 s, and 好き after a rest
        let l = Line { at: None, text: "君が 好き".into(), words: vec![(secs(1), secs(3), 6), (secs(5), secs(6), 13)] };
        let latin = l.respelled("kimi ga suki", &[(3, 4), (6, 7), (13, 12)]);
        assert_eq!(latin.words, [(secs(1), secs(2), 4), (secs(2), secs(3), 7), (secs(5), secs(6), 12)]);
        // marks that make no sense are left out, and a line without word timing has none
        assert_eq!(l.respelled("ō", &[(3, 1), (6, 9), (13, 2)]).words, [(secs(1), secs(6), 2)]);
        assert!(untimed("君")[0].respelled("kimi", &[(3, 4)]).words.is_empty());
    }
    #[test] fn chords_find_their_word() {
        let secs = Duration::from_secs;
        let l = Line { at: Some(secs(1)), text: "abcd efgh".into(), words: vec![(secs(1), secs(3), 4), (secs(5), secs(6), 9)] };
        assert_eq!([1, 2, 4, 9].map(|s| l.place(secs(s))), [0, 2, 4, 9]);
    }
    #[test] fn lines_without_word_timing_fill_in_too() {
        let secs = Duration::from_secs;
        let mut lines = parse_lrc("[00:00.00] ab cd\n[00:10.00] 君が好\n[00:20.00]\n[00:30.00] abcd");
        guess_words(&mut lines, secs(100));
        // evenly, done just before the next line; spaces take no time
        assert_eq!([0, 9, 10].map(|s| lines[0].place(secs(s))), [0, 5, 5]);
        assert_eq!((lines[1].words[0].2, lines[1].place(secs(19)), lines[2].words.len()), (3, 9, 0));
        // the last line isn't stretched over the 70 s after it
        assert_eq!((lines[3].place(secs(31)) < 4, lines[3].place(secs(46))), (true, 4));
    }
    #[test] fn radicals_become_kanji() { assert_eq!(real_kanji("会った\u{2f47}から\u{2f3c}x"), "会った日から心x") }
    #[test] fn translations_stay_with_their_lines() {
        let reply = json!([[["Satu\n", "a", null, null], ["Dua", "b", null, null]], null, "ja"]);
        assert_eq!((cut(&reply, 2), cut(&reply, 3)), (Some(vec!["Satu".into(), "Dua".into()]), None));
    }
    #[test] fn unisons_answer() {
        let reply = json!({"lines": [{"translation": "Halo "}, {"translation": null}, {"translation": "oh yeah"}]});
        assert_eq!(meanings(&reply, &untimed("你好\n♪\nOh yeah")), Some(vec!["Halo".into(), "".into(), "".into()]));
        assert_eq!(meanings(&reply, &untimed("你好")), None);
    }
    #[test] fn latin_letters_need_no_help() {
        assert!(!"Déjà vu, ơi! ♪ 24".chars().any(foreign) && "oh 夜".chars().any(foreign) && "Привет".chars().any(foreign));
    }
    #[test] #[ignore] fn live_unison_meaning() {
        let song = Song { id: String::new(), title: "Lemon".into(), artist: "Kenshi Yonezu".into(), thumb: None };
        let found = unison(&song, Duration::from_secs(256)).unwrap();
        let new = unison_meaning(&found.lines, "id").unwrap();
        assert!(new.len() == found.lines.len() && new.iter().filter(|l| !l.is_empty()).count() > 20, "{new:?}");
    }
    #[test] #[ignore] fn live_google() {
        for text in ["今日は雨が降る\n\n君に会いたい\nOh yeah", "你好\n\n我想你\nOh yeah"] {
            let (m, whole) = google(&untimed(text), "id").unwrap();
            assert!(whole && m[1].is_empty() && !m[2].is_empty(), "{m:?}");
        }
    }
    #[test] fn the_timing_most_agree_on() {
        let hit = |id: u32, lrc: &str| json!({"id": id, "syncedLyrics": lrc});
        let (album, acoustic) = ("[00:00.61] I'm\n[03:24.62] And", "[00:04.75]I'm\n[03:46.41]And\n[03:50.00]");
        let hits = [hit(1, album), hit(2, acoustic), hit(3, album), hit(4, "[00:04.90] I'm\n[03:46.00] And"), hit(5, acoustic), json!({"id": 6, "syncedLyrics": null})];
        let id = |some: &[usize]| agreed(&some.iter().map(|&i| &hits[i]).collect::<Vec<_>>()).map(|h| h["id"].as_u64().unwrap());
        assert_eq!((id(&[0, 1, 2, 3, 4, 5]), id(&[0, 1]), id(&[5])), (Some(2), Some(1), None));
    }
    #[test] fn another_version_gives_only_its_words() {
        let album = [serde_json::json!({"duration": 204, "syncedLyrics": "[00:00.61] I'm\n[03:20.62] And"})];
        assert!(pick(&album, Duration::from_secs(205)).unwrap().iter().all(|l| l.at.is_some()));
        assert_eq!(pick(&album, Duration::from_secs(245)).unwrap(), untimed("I'm\nAnd"));
        assert!(pick(&[], Duration::from_secs(245)).is_none());
    }
    #[test] #[ignore] fn live_acoustic() {
        let song = Song { id: String::new(), title: "Mr. Loverman (Acoustic)".into(), artist: "Ricky Montgomery".into(), thumb: None };
        assert!(lrclib(&song, Duration::from_secs(238)).unwrap().lines[0].at.unwrap().as_secs() == 4);
    }
    #[test] fn formats() {
        assert_eq!(parse_lrc("[ar:x]\n[01:02.50] Hi"), [Line { at: Some(Duration::from_millis(62500)), text: "Hi".into(), words: vec![] }]);
        let t = parse_ttml(r#"<p begin="00:01:02.500" end="2"><span>Rock</span> &#x26;  <span>roll</span></p><p begin="3s">x</p>"#);
        assert_eq!((t[0].at, t[0].text.as_str(), t[1].at), (Some(Duration::from_millis(62500)), "Rock & roll", Some(Duration::from_secs(3))));
    }
}
