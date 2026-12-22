//! Lyrics in Latin letters, made on this PC by lyric-romanizer. That is JavaScript, so it runs in a page nobody sees,
//! in the WebView2 the sign-in uses too. Its source is in romanizer/, built into assets/romanizer/.
use crate::store;
use serde_json::{Value, json};
use std::borrow::Cow;
use wry::{WebContext, WebView, WebViewBuilder, http::{Request, Response}, raw_window_handle::HasWindowHandle};

/// Close it (drop it) once it answered: a page takes a lot of memory.
pub struct Romanizer { _web: WebView, _context: WebContext }

impl Romanizer {
    /// `answer` hears once: a line in Latin letters for each of `lines`, empty where that adds nothing.
    pub fn open(window: &impl HasWindowHandle, lines: &[&str], answer: impl Fn(Result<Vec<String>, String>) + 'static) -> Result<Self, String> {
        let mut context = WebContext::new(Some(store::dir().join("webview").join("romanizer")));
        let count = lines.len();
        let web = WebViewBuilder::new_with_web_context(&mut context).with_incognito(true).with_visible(false).with_focused(false)
            .with_initialization_script(format!("window.LINES = {}", json!(lines)))
            .with_custom_protocol("kasic".into(), |_, ask| serve(ask.uri().path()))
            .with_ipc_handler(move |m: Request<String>| answer(read(m.body(), count)))
            .with_url("kasic://localhost/").build_as_child(window).map_err(|e| format!("Windows couldn't start the romanizer: {e}"))?;
        Ok(Romanizer { _web: web, _context: context })
    }
}

fn read(message: &str, count: usize) -> Result<Vec<String>, String> {
    serde_json::from_str::<Value>(message).ok().and_then(|m| m["lines"].as_array()?.iter().map(|l| l.as_str().map(Into::into)).collect::<Option<Vec<String>>>())
        .filter(|l| l.len() == count).ok_or("These lyrics couldn't be romanized".into())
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
        assert_eq!(read(r#"{"lines":["a",""]}"#, 2), Ok(vec!["a".into(), String::new()]));
        assert!(read(r#"{"lines":["a"]}"#, 2).is_err() && read(r#"{"error":"x"}"#, 0).is_err() && read("", 0).is_err());
    }
    #[test] fn serves_only_its_own_files() {
        assert!(DICT.iter().all(|(name, _)| serve(name).body().starts_with(&[0x1f, 0x8b])));
        assert_eq!((serve("/page.js").status().as_u16(), serve("/dict/../account").status().as_u16()), (200, 404));
    }
}
