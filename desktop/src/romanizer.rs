//! Lyrics in Latin letters, made on this PC by lyric-romanizer. That is JavaScript, so it runs in a page nobody sees,
//! in the WebView2 the sign-in uses too. Its source is in romanizer/, built into assets/romanizer/.
use crate::{lyrics::Line, store};
use serde_json::{Value, json};
use std::borrow::Cow;
use wry::{WebContext, WebView, WebViewBuilder, http::{Request, Response}, raw_window_handle::HasWindowHandle};

/// Close it (drop it) once it answered: a page takes a lot of memory.
pub struct Romanizer { _web: WebView, _context: WebContext }

impl Romanizer {
    /// `answer` hears once: each of `lines` in Latin letters, sung in step with it; empty where that adds nothing.
    pub fn open(window: &impl HasWindowHandle, lines: Vec<Line>, answer: impl Fn(Result<Vec<Line>, String>) + 'static) -> Result<Self, String> {
        let mut context = WebContext::new(Some(store::dir().join("webview").join("romanizer")));
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        let script = format!("window.LINES = {}", json!(texts));
        let web = WebViewBuilder::new_with_web_context(&mut context).with_incognito(true).with_visible(false).with_focused(false)
            .with_initialization_script(script)
            .with_custom_protocol("kasic".into(), |_, ask| serve(ask.uri().path()))
            .with_ipc_handler(move |m: Request<String>| answer(read(m.body(), &lines)))
            .with_url("kasic://localhost/").build_as_child(window).map_err(|e| format!("Windows couldn't start the romanizer: {e}"))?;
        Ok(Romanizer { _web: web, _context: context })
    }
}

fn read(message: &str, lines: &[Line]) -> Result<Vec<Line>, String> {
    let line = |(l, of): (&Value, &Line)| {
        let marks: Vec<_> = l["marks"].as_array()?.iter().filter_map(|m| Some((m[0].as_u64()? as usize, m[1].as_u64()? as usize))).collect();
        Some(of.respelled(l["text"].as_str()?, &marks))
    };
    serde_json::from_str::<Value>(message).ok().and_then(|m| m["lines"].as_array().filter(|l| l.len() == lines.len())?.iter().zip(lines).map(line).collect::<Option<Vec<Line>>>())
        .ok_or("These lyrics couldn't be romanized".into())
}

macro_rules! dict { ($($name:literal),*) => { &[$((concat!("/dict/", $name), include_bytes!(concat!("../assets/romanizer/dict/", $name)))),*] } }
const DICT: &[(&str, &[u8])] = dict!["base.dat.gz", "cc.dat.gz", "check.dat.gz", "tid.dat.gz", "tid_map.dat.gz", "tid_pos.dat.gz",
    "unk.dat.gz", "unk_char.dat.gz", "unk_compat.dat.gz", "unk_invoke.dat.gz", "unk_map.dat.gz", "unk_pos.dat.gz"];

fn serve(path: &str) -> Response<Cow<'static, [u8]>> {
    let (kind, body): (_, &[u8]) = match path {
        "/" => ("text/html", b"<!doctype html><meta charset=utf-8><script defer src=/page.js></script>"),
        "/page.js" => ("text/javascript; charset=utf-8", include_bytes!("../assets/romanizer/page.js")),
        _ => ("application/octet-stream", DICT.iter().find(|(name, _)| *name == path).map_or(&[], |(_, data)| data)),
    };
    // the page talks to nobody but Kasic
    Response::builder().status(if body.is_empty() { 404 } else { 200 }).header("Content-Type", kind).header("Content-Security-Policy", "default-src 'self'").body(body.into()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn answers_fit_the_lines() {
        let lines = [Line { text: "가".into(), ..Default::default() }, Line::default()];
        assert_eq!(read(r#"{"lines":[{"text":"ga","marks":[[3,2]]},{"text":"","marks":[]}]}"#, &lines).unwrap().iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["ga", ""]);
        assert!(read(r#"{"lines":[{"text":"ga","marks":[]}]}"#, &lines).is_err() && read(r#"{"error":"x"}"#, &[]).is_err() && read("", &[]).is_err());
    }
    #[test] fn serves_only_its_own_files() {
        assert!(DICT.iter().all(|(name, _)| serve(name).body().starts_with(&[0x1f, 0x8b])));
        assert_eq!((serve("/page.js").status().as_u16(), serve("/dict/../account").status().as_u16()), (200, 404));
    }
}
