//! The signed-in Google account: its youtube.com cookies, kept on this PC only. Ported from the Android app's Account.kt.
use crate::store;
use std::{ptr, sync::{LazyLock, Mutex}, time::{SystemTime, UNIX_EPOCH}};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA1_ALG_HANDLE, BCryptHash};

static COOKIES: LazyLock<Mutex<String>> = LazyLock::new(|| Mutex::new(store::load_account()));

pub const LOGIN: &str = "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true&continue=https%3A%2F%2Fmusic.youtube.com%2F";

fn pairs(cookies: &str) -> Vec<(&str, &str)> { cookies.split(';').filter_map(|c| c.trim().split_once('=')).filter(|(k, _)| !k.is_empty()).collect() }
fn get<'a>(cookies: &'a str, name: &str) -> Option<&'a str> { pairs(cookies).into_iter().find(|(k, _)| *k == name).map(|(_, v)| v) }
fn valid(cookies: &str) -> bool { get(cookies, "SAPISID").or(get(cookies, "__Secure-3PAPISID")).is_some() }

pub fn signed_in() -> bool { valid(&COOKIES.lock().unwrap()) }

/// True when these cookies are a sign-in.
pub fn sign_in(cookies: String) -> bool {
    if !valid(&cookies) { return false }
    store::save_account(&cookies);
    *COOKIES.lock().unwrap() = cookies;
    true
}

pub fn sign_out() { let mut c = COOKIES.lock().unwrap(); c.clear(); store::save_account(""); }

/// Cookie and SAPISIDHASH headers for a request from `origin` (as yt-dlp builds them); none when signed out.
pub fn headers(origin: &str) -> Vec<(&'static str, String)> {
    let c = COOKIES.lock().unwrap();
    if !valid(&c) { return vec![] }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    vec![("Cookie", c.clone()), ("Authorization", authorization(&c, now, origin)), ("X-Goog-AuthUser", "0".into()), ("X-Origin", origin.into())]
}

fn authorization(cookies: &str, now: u64, origin: &str) -> String {
    let (one, three) = (get(cookies, "__Secure-1PAPISID"), get(cookies, "__Secure-3PAPISID"));
    [("SAPISIDHASH", get(cookies, "SAPISID").or(three)), ("SAPISID1PHASH", one), ("SAPISID3PHASH", three)].into_iter()
        .filter_map(|(scheme, id)| Some(format!("{scheme} {now}_{}", sha1(&format!("{now} {} {origin}", id?))))).collect::<Vec<_>>().join(" ")
}

/// Keeps cookies YouTube rotates, or the sign-in goes stale. `sent` is the cookies the request went out with:
/// a reply that arrives after signing out, or into another account, changes nothing.
pub fn absorb(sent: &str, set: &[String]) {
    let mut c = COOKIES.lock().unwrap();
    if set.is_empty() || !valid(&c) || get(&c, "SAPISID") != get(sent, "SAPISID") { return }
    let new = merged(&c, set);
    if new != *c { store::save_account(&new); *c = new }
}

fn merged(cookies: &str, set: &[String]) -> String {
    let mut all: Vec<(String, String)> = pairs(cookies).into_iter().map(|(k, v)| (k.into(), v.into())).collect();
    for (k, v) in set.iter().filter_map(|s| s.split(';').next()?.trim().split_once('=')).filter(|(_, v)| !v.is_empty() && *v != "EXPIRED") {
        match all.iter_mut().find(|(name, _)| name == k) { Some(old) => old.1 = v.into(), None => all.push((k.into(), v.into())) }
    }
    all.into_iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ")
}

fn sha1(s: &str) -> String {
    let mut out = [0u8; 20];
    // SAFETY: Windows' built-in SHA-1; both buffers are as long as said
    unsafe { BCryptHash(BCRYPT_SHA1_ALG_HANDLE, ptr::null(), 0, s.as_ptr(), s.len() as u32, out.as_mut_ptr(), 20) };
    out.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn signs_requests() {
        assert_eq!(sha1("abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(authorization("a=1; SAPISID=x", 5, "o"), format!("SAPISIDHASH 5_{}", sha1("5 x o")));
        assert_eq!(authorization("__Secure-3PAPISID=y", 5, "o").matches("5_").count(), 2);
        assert!(!valid("SID=1") && valid("SID=1; SAPISID=a=b") && get("SAPISID=a=b", "SAPISID") == Some("a=b"));
    }
    #[test] fn keeps_rotated_cookies() {
        let set = ["SIDCC=new; path=/; secure".to_string(), "X=EXPIRED".into(), "Y=; path=/".into(), "Z=9".into()];
        assert_eq!(merged("SAPISID=x; SIDCC=old; X=1; Y=2", &set), "SAPISID=x; SIDCC=new; X=1; Y=2; Z=9");
    }
}
