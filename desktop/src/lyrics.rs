//! Lyrics from open sources, best first: Unison, LRCLIB, then YouTube Music's own tab. Ported from the Android app's Lyrics.kt.
use crate::yt::{self, HTTP, Song};
use regex::Regex;
use serde_json::Value;
use std::{sync::LazyLock, time::Duration};
use windows_sys::Win32::Globalization::{NormalizationKC, NormalizeString};

/// `at` is when the line starts; None when the lyrics have no timing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub at: Option<Duration>, pub text: String,
    /// when each word is sung (from, to) and the byte of `text` it ends at; empty when the source only times lines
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

pub fn fetch(song: &Song, length: Duration) -> Option<Lyrics> {
    let mut words = None;
    let tries: [&dyn Fn() -> Option<Lyrics>; 3] = [&|| unison(song, length), &|| lrclib(song, length), &|| youtube(song)];
    for t in tries {
        let Some(mut l) = t().filter(|l| !l.lines.is_empty()) else { continue };
        for line in &mut l.lines { line.text = real_kanji(&line.text) }
        if l.synced() { return Some(l) }
        words = words.or(Some(l)); // keep looking for timed lyrics, but remember the words
    }
    words
}

#[derive(Clone, Copy, Debug)]
pub enum Extra { Latin, Meaning }

/// Each line in Latin letters, or in `lang`; empty where that adds nothing. From Google Translate, as Better Lyrics does.
pub fn extra(lines: &[Line], what: Extra, lang: &str) -> Result<Vec<String>, String> {
    let mut out = vec![String::new(); lines.len()];
    let full: Vec<usize> = (0..lines.len()).filter(|&i| !lines[i].text.trim().is_empty()).collect();
    // line breaks get lost in Latin letters and bars in translations, so each is asked for in the way that works
    let (part, between, at, column) = match what { Extra::Latin => ("rm", " |\n", '|', 3), Extra::Meaning => ("t", "\n", '\n', 0) };
    // it takes a few thousand letters at a time
    for some in full.chunks(40) {
        let text = some.iter().map(|&i| lines[i].text.replace('|', " ")).collect::<Vec<_>>().join(between);
        let reply: Value = HTTP.post("https://translate.googleapis.com/translate_a/single").query_pairs([("client", "gtx"), ("sl", "auto"), ("tl", lang), ("dt", part)])
            .send_form([("q", text)]).and_then(|mut r| r.body_mut().read_json()).map_err(|e| match e {
                ureq::Error::StatusCode(429) => "Google Translate wants a break. Try again in a while",
                _ => "Couldn't reach Google Translate",
            })?;
        if matches!(what, Extra::Meaning) && reply[2] == lang { continue }
        for (&i, new) in some.iter().zip(cut(&reply, column, at, some.len())) {
            if new.to_lowercase() != lines[i].text.trim().to_lowercase() { out[i] = new }
        }
    }
    Ok(out)
}

/// Google's answer cut back into lines; nothing when the lines don't add up, rather than words under the wrong line.
fn cut(reply: &Value, part: usize, at: char, count: usize) -> Vec<String> {
    let all: String = reply[0].as_array().into_iter().flatten().filter_map(|s| s[part].as_str()).collect();
    Some(all.split(at).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>()).filter(|l| l.len() == count).unwrap_or_default()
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
    let hits = reply.as_array()?;
    let timed = |h: &&Value| h["syncedLyrics"].as_str().is_some_and(|s| !s.trim().is_empty());
    // names alone can match a cover or a remix, so prefer a hit as long as this song
    let close: Vec<&Value> = hits.iter().filter(|h| length.is_zero() || (h["duration"].as_f64().unwrap_or(0.0) - length.as_secs_f64()).abs() <= 3.0).collect();
    let best = close.iter().copied().find(timed).or(close.first().copied()).or_else(|| hits.iter().find(timed))?;
    let lines = if timed(&best) { parse_lrc(best["syncedLyrics"].as_str()?) } else { untimed(best["plainLyrics"].as_str()?) };
    Some(Lyrics { lines, credit: vec![("Lyrics from LRCLIB".into(), "https://lrclib.net".into())] })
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
    TAG.replace_all(xml, "").replace("&apos;", "'").replace("&#39;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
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
    #[test] fn radicals_become_kanji() { assert_eq!(real_kanji("会った\u{2f47}から\u{2f3c}x"), "会った日から心x") }
    #[test] fn extras_stay_with_their_lines() {
        let reply = serde_json::json!([[["Satu\n", "a", null, null], ["Dua", "b", null, null], [null, null, null, "ichi | ni"]], null, "ja"]);
        assert_eq!((cut(&reply, 3, '|', 2), cut(&reply, 0, '\n', 2)), (vec!["ichi".into(), "ni".into()], vec!["Satu".into(), "Dua".into()]));
        assert_eq!(cut(&reply, 3, '|', 3), Vec::<String>::new());
    }
    #[test] #[ignore] fn live_extras() {
        for (text, latin) in [("今日は雨が降る\n\n君に会いたい\nOh yeah", "kimi"), ("안녕\n\n보고 싶어요\nOh yeah", "sip"), ("你好\n\n我想你\nOh yeah", "xi")] {
            let ask = |what| extra(&untimed(text), what, "id").unwrap();
            let (l, m) = (ask(Extra::Latin), ask(Extra::Meaning));
            assert!(l[1].is_empty() && l[2].to_lowercase().contains(latin) && !m[2].is_empty(), "{l:?} {m:?}");
        }
    }
    #[test] fn formats() {
        assert_eq!(parse_lrc("[ar:x]\n[01:02.50] Hi"), [Line { at: Some(Duration::from_millis(62500)), text: "Hi".into(), words: vec![] }]);
        let t = parse_ttml(r#"<p begin="00:01:02.500" end="2"><span>Rock</span> &amp;  <span>roll</span></p><p begin="3s">x</p>"#);
        assert_eq!((t[0].at, t[0].text.as_str(), t[1].at), (Some(Duration::from_millis(62500)), "Rock & roll", Some(Duration::from_secs(3))));
    }
}
