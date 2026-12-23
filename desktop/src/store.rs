//! What Kasic keeps on this PC, in %LOCALAPPDATA%\Kasic: settings, likes, downloads, and the sign-in, encrypted by Windows for this user.
use crate::{tune::{MOST, Tune}, yt::Song};
use serde_json::{Value, json};
use std::{collections::{HashSet, VecDeque}, fs, io::{ErrorKind, Write}, path::{Path, PathBuf}, ptr, thread, time::Duration};
use windows_sys::Win32::{Foundation::LocalFree, Globalization::GetUserDefaultLocaleName, Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData}};

pub fn dir() -> PathBuf { PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Kasic") }

/// Written beside the old file and swapped in, so a crash never leaves half a file.
fn write(name: &str, data: &[u8]) -> std::io::Result<()> {
    let path = dir().join(name);
    fs::create_dir_all(path.parent().unwrap())?;
    let new = path.with_extension("new");
    let mut file = fs::File::create(&new)?;
    file.write_all(data)?;
    // on the disk before it takes the old one's place: a power cut would leave an empty file
    file.sync_all()?;
    drop(file);
    fs::rename(new, path)
}

/// shortcut: the last window to save wins when two are open; lock the file if that ever matters
#[derive(Default)]
pub struct Saved {
    /// 0: as Windows, 1: light, 2: dark
    pub theme: u8,
    pub volume: f32,
    /// what others see in Listen together
    pub name: String,
    /// host: ask before letting people in
    pub approve: bool,
    pub romanize: bool,
    pub translate: bool,
    /// chords above the lyrics
    pub chords: bool,
    /// 1 is as designed
    pub lyric_size: f32,
    pub lyric_blur: bool,
    /// similar songs follow the queue
    pub autoplay: bool,
    /// leave explicit songs out
    pub clean: bool,
    /// the sound output's name; None goes with Windows
    pub output: Option<String>,
    pub tune: Tune,
    pub likes: HashSet<String>,
    /// liked while signed out: the account doesn't know them yet
    pub unsent: HashSet<String>,
    /// oldest first, with their lengths
    pub downloads: Vec<(Song, Duration)>,
    /// still to be downloaded, also after a restart
    pub getting: VecDeque<Song>,
    /// the settings on disk could be neither read nor moved: saving would destroy them
    locked: bool,
}

impl Saved {
    /// And what to tell the listener, if the settings couldn't be read.
    pub fn load() -> (Self, Option<String>) { Self::load_from(&dir().join("settings.json")) }

    fn load_from(path: &Path) -> (Self, Option<String>) {
        for _ in 0..5 {
            match fs::read(path) {
                Ok(b) => match serde_json::from_slice::<Value>(&b) { Ok(v) if v.is_object() => return (Self::from(&v), None), _ => break },
                Err(e) if e.kind() == ErrorKind::NotFound => return (Self::from(&Value::Null), None),
                // another program has it open
                Err(_) => thread::sleep(Duration::from_millis(200)),
            }
        }
        // kept aside: the next save would write over the likes and downloads in it
        if fs::rename(path, path.with_extension("bad.json")).is_err() {
            return (Saved { locked: true, ..Self::from(&Value::Null) }, Some("Another program is using Kasic's settings. Nothing you change now is kept: close Kasic and open it again".into()))
        }
        (Self::from(&Value::Null), Some("Your settings couldn't be read, so Kasic starts with new ones. The old file is kept as settings.bad.json".into()))
    }

    fn from(v: &Value) -> Self {
        let song = |d: &Value| Some(Song {
            id: d["id"].as_str().filter(|i| safe(i))?.into(), title: d["title"].as_str()?.into(), artist: d["artist"].as_str()?.into(), thumb: d["thumb"].as_str().map(Into::into),
        });
        let list = |k: &str| v[k].as_array().into_iter().flatten();
        Saved {
            theme: v["theme"].as_u64().unwrap_or(0).min(2) as u8,
            volume: (v["volume"].as_f64().unwrap_or(0.8) as f32).clamp(0.0, 1.0),
            name: v["name"].as_str().unwrap_or("").into(),
            approve: v["approve"].as_bool().unwrap_or(true),
            romanize: v["romanize"] == true,
            translate: v["translate"] == true,
            chords: v["chords"] == true,
            lyric_size: (v["lyric_size"].as_f64().unwrap_or(1.0) as f32).clamp(0.6, 1.4),
            lyric_blur: v["lyric_blur"] != false,
            autoplay: v["autoplay"] != false,
            clean: v["clean"] == true,
            output: v["output"].as_str().map(Into::into),
            tune: Tune { bands: std::array::from_fn(|i| (v["bands"][i].as_f64().unwrap_or(0.0) as f32).clamp(-MOST, MOST)), mono: v["mono"] == true, karaoke: false, key: 0 },
            likes: list("likes").filter_map(|i| Some(i.as_str()?.to_string())).collect(),
            // likes from before 0.4.3 aren't in here: they may be another account's, so they are never sent
            unsent: list("unsent").filter_map(|i| Some(i.as_str()?.to_string())).collect(),
            downloads: list("downloads").filter_map(|d| Some((song(d)?, Duration::from_secs(d["seconds"].as_u64()?)))).collect(),
            getting: list("getting").filter_map(song).collect(),
            locked: false,
        }
    }

    fn json(&self) -> Value {
        let song = |s: &Song| json!({"id": s.id, "title": s.title, "artist": s.artist, "thumb": s.thumb});
        json!({"theme": self.theme, "volume": self.volume, "name": self.name, "approve": self.approve, "romanize": self.romanize, "translate": self.translate, "chords": self.chords,
            "lyric_size": self.lyric_size, "lyric_blur": self.lyric_blur, "autoplay": self.autoplay, "clean": self.clean, "output": self.output, "bands": self.tune.bands, "mono": self.tune.mono, "likes": self.likes, "unsent": self.unsent,
            "downloads": self.downloads.iter().map(|(s, d)| { let mut o = song(s); o["seconds"] = d.as_secs().into(); o }).collect::<Vec<_>>(),
            "getting": self.getting.iter().map(song).collect::<Vec<_>>()})
    }

    /// Every choice as it came. What the listener made or saved stays.
    pub fn reset(&mut self) {
        let old = std::mem::replace(self, Self::from(&Value::Null));
        (self.name, self.likes, self.unsent, self.downloads, self.getting, self.locked) = (old.name, old.likes, old.unsent, old.downloads, old.getting, old.locked);
    }

    pub fn save(&self) -> Result<(), String> { if self.locked { return Ok(()) } write("settings.json", self.json().to_string().as_bytes()).map_err(|e| format!("Kasic couldn't save its settings: {e}")) }
    pub fn download(&self, id: &str) -> Option<Duration> { self.downloads.iter().find(|(s, _)| s.id == id).map(|(_, d)| *d) }
}

/// Song ids become file names: only what YouTube's ids are made of.
fn safe(id: &str) -> bool { id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') }

fn song_file(id: &str) -> Option<PathBuf> { safe(id).then(|| PathBuf::from("downloads").join(format!("{id}.audio"))) }
pub fn read_song(id: &str) -> Option<Vec<u8>> { fs::read(dir().join(song_file(id)?)).ok() }
pub fn delete_song(id: &str) { if let Some(f) = song_file(id) { let _ = fs::remove_file(dir().join(f)); } }
pub fn downloads_size() -> u64 { fs::read_dir(dir().join("downloads")).into_iter().flatten().flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum() }
pub fn write_song(id: &str, data: &[u8]) -> Result<(), String> {
    let file = song_file(id).ok_or("This song can't be saved.")?;
    write(file.to_str().unwrap(), data).map_err(|e| format!("Couldn't save the song: {e}"))
}

/// shortcut: never cleaned up, a few KB a song; drop the oldest if the folder ever gets big
pub fn read_extra(key: &str) -> Option<Vec<String>> { serde_json::from_slice(&fs::read(dir().join("lyrics").join(key)).ok()?).ok() }
pub fn write_extra(key: &str, lines: &[String]) { let _ = write(&format!("lyrics/{key}"), json!(lines).to_string().as_bytes()); }

pub fn clear_extras() { let _ = fs::remove_dir_all(dir().join("lyrics")); }

pub fn save_account(cookies: &str) {
    if cookies.is_empty() { let _ = fs::remove_file(dir().join("account")); return }
    if let Some(sealed) = seal(cookies.as_bytes(), true) { let _ = write("account", &sealed); }
}
pub fn load_account() -> String {
    fs::read(dir().join("account")).ok().and_then(|b| seal(&b, false)).and_then(|b| String::from_utf8(b).ok()).unwrap_or_default()
}

/// Windows' own encryption: only this Windows user can open it again.
fn seal(data: &[u8], lock: bool) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: data.len().try_into().ok()?, pbData: data.as_ptr() as *mut u8 };
    let mut to = CRYPT_INTEGER_BLOB { cbData: 0, pbData: ptr::null_mut() };
    // SAFETY: both blobs outlive the call; Windows allocates `to`, which is copied and freed here
    unsafe {
        let ok = if lock { CryptProtectData(&from, ptr::null(), ptr::null(), ptr::null(), ptr::null(), 0, &mut to) }
            else { CryptUnprotectData(&from, ptr::null_mut(), ptr::null(), ptr::null(), ptr::null(), 0, &mut to) };
        if ok == 0 { return None }
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(to.pbData.cast());
        Some(out)
    }
}

/// The language Windows is set to, as Google Translate names it.
pub fn language() -> String {
    let mut name = [0u16; 85];
    // SAFETY: the buffer is as long as said
    let n = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
    let name = String::from_utf16_lossy(&name[..(n.max(1) - 1) as usize]);
    if name.starts_with("zh") { return if name.contains("TW") || name.contains("HK") || name.contains("Hant") { "zh-TW" } else { "zh-CN" }.into() }
    name.split('-').next().filter(|l| !l.is_empty()).unwrap_or("en").into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    #[test] fn settings_come_back() {
        let song = |id: &str| (Song { id: id.into(), title: "T".into(), artist: "A".into(), thumb: None }, Duration::from_secs(9));
        let s = Saved { theme: 1, volume: 0.5, approve: false, translate: true, likes: ["x".to_string()].into(), unsent: ["x".to_string()].into(), downloads: vec![song("abcdefghi-_"), song("../../evil!")], getting: [song("12345678901").0].into(), ..Default::default() };
        let back = Saved::from(&s.json());
        assert_eq!((back.theme, back.volume, back.approve, back.translate, back.likes.len()), (1, 0.5, false, true, 1));
        assert_eq!(back.downloads, vec![song("abcdefghi-_")]); // a name that isn't a YouTube id never becomes a path
        assert_eq!((back.getting.len(), &back.unsent), (1, &back.likes));
        let mut s = Saved { clean: true, output: Some("Headphones".into()), autoplay: false, lyric_size: 1.2, tune: Tune { bands: [3.0; 10], mono: true, karaoke: false, key: 0 }, name: "Me".into(), ..back };
        let back = Saved::from(&s.json());
        assert_eq!((back.clean, back.output.as_deref(), back.autoplay, back.lyric_size, back.tune), (true, Some("Headphones"), false, 1.2, s.tune));
        s.reset();
        assert!(!s.clean && s.autoplay && s.lyric_blur && s.output.is_none() && s.tune == Tune::default());
        assert_eq!((s.name.as_str(), s.likes.len(), s.downloads.len(), s.getting.len()), ("Me", 1, 1, 1));
        assert!(Saved::from(&Value::Null).approve && song_file("..\\account").is_none());
    }
    #[test] fn damaged_settings_are_kept_aside() {
        let dir = std::env::temp_dir().join(format!("kasic-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        assert!(Saved::load_from(&path).1.is_none()); // the first start
        fs::write(&path, r#"{"likes":["a"]}"#).unwrap();
        let old = Saved::load_from(&path).0; // before 0.4.3: kept, never sent
        assert_eq!((old.likes.len(), old.unsent.len()), (1, 0));
        fs::write(&path, r#"{"likes":["a""#).unwrap();
        assert!(Saved::load_from(&path).1.is_some() && !path.exists());
        assert_eq!(fs::read(dir.join("settings.bad.json")).unwrap(), br#"{"likes":["a""#);
        // held by another program: neither read nor moved, so never written over
        fs::write(&path, r#"{"likes":["a"]}"#).unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let mut saved = Saved::load_from(&path).0;
        assert!(saved.locked && saved.save().is_ok());
        saved.reset();
        assert!(saved.locked);
        drop(held);
        assert_eq!(Saved::load_from(&path).0.likes.len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn sign_in_is_encrypted() {
        let sealed = seal(b"SAPISID=secret", true).unwrap();
        assert!(!sealed.windows(6).any(|w| w == b"secret"));
        assert_eq!(seal(&sealed, false).unwrap(), b"SAPISID=secret");
        assert!(seal(b"nonsense", false).is_none());
    }
}
