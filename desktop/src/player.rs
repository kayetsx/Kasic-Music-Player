//! Plays one song, from memory or while it loads. rodio does the decoding and the sound output.
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Source, cpal::{self, ErrorKind, traits::{DeviceTrait, HostTrait}}};
use crate::{karaoke::Track, stream::Pieces, tune::{Shared, Tuned}};
use std::{io::Cursor, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering::Relaxed}}, thread, time::Duration};

#[derive(Clone)]
pub enum Sound { Whole(Arc<[u8]>), Long(Arc<Pieces>) }

#[derive(Default)]
pub struct Player {
    out: Option<MixerDeviceSink>,
    /// set from the sound thread when the output device is gone (headphones unplugged)
    lost: Arc<AtomicBool>,
    song: Option<Sound>,
    now: Option<Arc<rodio::Player>>,
    /// a long song: where `now` started
    from: Duration,
    /// a long song's first piece is on its way
    waiting: Arc<AtomicBool>,
    /// tells a long song's loading to end
    stop: Arc<AtomicBool>,
    /// why a long song can't go on
    trouble: Arc<Mutex<Option<String>>>,
    volume: f32,
    /// the output to play on, by name; None goes with Windows
    output: Option<String>,
    pub tune: Arc<Shared>,
}

impl Drop for Player { fn drop(&mut self) { self.halt() } }

pub fn decode(song: Arc<[u8]>) -> Result<impl Source + Send + 'static, String> {
    let len = song.len() as u64;
    let hint = if song.get(4..8) == Some(b"ftyp") { "mp4" } else { "aac" };
    Decoder::builder().with_data(Cursor::new(song)).with_byte_len(len).with_seekable(true).with_hint(hint).build().map_err(|_| "Kasic can't read this song's audio.".into())
}

fn name(device: &cpal::Device) -> Option<String> { Some(device.description().ok()?.name().to_string()) }
/// The sound outputs Windows has now.
pub fn outputs() -> Vec<String> { cpal::default_host().output_devices().into_iter().flatten().filter_map(|d| name(&d)).collect() }

impl Player {
    pub fn load(&mut self, song: Sound, at: Duration, playing: bool) -> Result<(), String> {
        if let Sound::Long(_) = song { *self.tune.song.lock().unwrap() = None }
        self.song = Some(song);
        self.begin(at, playing)
    }

    fn begin(&mut self, at: Duration, playing: bool) -> Result<(), String> {
        self.halt();
        if self.lost.swap(false, Relaxed) { self.out = None }
        if self.out.is_none() {
            let lost = self.lost.clone();
            let mut out = match self.output.as_ref().and_then(|want| cpal::default_host().output_devices().ok()?.find(|d| name(d).as_ref() == Some(want))) {
                Some(device) => DeviceSinkBuilder::from_device(device),
                None => DeviceSinkBuilder::from_default_device(),
            }
                .and_then(|b| b.with_error_callback(move |e| if matches!(e.kind(), ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated) { lost.store(true, Relaxed) }).open_sink_or_fallback())
                .map_err(|_| "Windows has no sound output to play on.")?;
            out.log_on_drop(false);
            self.out = Some(out);
        }
        let now = rodio::Player::connect_new(self.out.as_ref().unwrap().mixer());
        now.set_volume(self.volume);
        if !playing { now.pause() }
        let now = Arc::new(now);
        self.now = Some(now.clone());
        match self.song.clone().ok_or("Nothing is loaded.")? {
            Sound::Whole(data) => { now.append(Tuned::new(decode(data.clone())?, self.tune.clone(), Some(self.track(data)))); if !at.is_zero() { self.seek(at) } }
            Sound::Long(pieces) => {
                self.from = at;
                self.waiting.store(true, Relaxed);
                let (waiting, stop, trouble, tune) = (self.waiting.clone(), self.stop.clone(), self.trouble.clone(), self.tune.clone());
                thread::spawn(move || match pieces.open(at, stop, trouble.clone()) {
                    Ok(sound) => { now.append(Tuned::new(sound, tune, None)); waiting.store(false, Relaxed) }
                    // still `waiting`, so the song doesn't count as finished before recover() tells
                    Err(e) => *trouble.lock().unwrap() = Some(e),
                });
            }
        }
        Ok(())
    }

    /// The song's version without the singer: goes on with it when the same song starts again.
    fn track(&self, data: Arc<[u8]>) -> Arc<Track> {
        let mut now = self.tune.song.lock().unwrap();
        if let Some((_, track)) = now.as_ref().filter(|s| Arc::ptr_eq(&s.0, &data)) { return track.clone() }
        let track = Arc::new(Track::default());
        *now = Some((data, track.clone()));
        track
    }
    /// Karaoke is on, but the singer is still there: its download or its first seconds aren't ready.
    pub fn preparing(&self) -> bool { self.tune.karaoke() && self.whole().is_some() && self.tune.song.lock().unwrap().as_ref().is_some_and(|s| !s.1.ready()) }

    /// Lets go of what plays now. New flags for the next: the old song's threads keep theirs.
    fn halt(&mut self) {
        self.stop.store(true, Relaxed);
        (self.now, self.from) = (None, Duration::ZERO);
        (self.stop, self.waiting, self.trouble) = Default::default();
    }

    /// Moves to a new output device after the old one went away, and tells when a long song can't go on; `position` stays where it was.
    pub fn recover(&mut self) -> Result<(), String> {
        let trouble = self.trouble.lock().unwrap().take();
        if let Some(e) = trouble { let at = self.position(); self.stop(); self.from = at; return Err(e) }
        if !self.lost.load(Relaxed) || self.now.is_none() { return Ok(()) }
        let (at, playing) = (self.position(), self.playing());
        self.begin(at, playing)
    }

    /// Goes on, on another output.
    pub fn set_output(&mut self, output: Option<String>) -> Result<(), String> {
        if self.output == output { return Ok(()) }
        self.output = output;
        let (at, playing, over) = (self.position(), self.playing(), self.finished());
        if self.now.is_none() || over { self.lost.store(self.out.is_some(), Relaxed); return Ok(()) }
        self.out = None;
        self.begin(at, playing)
    }

    pub fn stop(&mut self) { self.halt(); self.song = None; *self.tune.song.lock().unwrap() = None }
    pub fn waiting(&self) -> bool { self.waiting.load(Relaxed) }
    /// The song's data, when all of it is here.
    pub fn whole(&self) -> Option<Arc<[u8]>> { match &self.song { Some(Sound::Whole(data)) => Some(data.clone()), _ => None } }
    pub fn loaded(&self) -> bool { self.song.is_some() }
    pub fn finished(&self) -> bool { !self.waiting() && self.now.as_ref().is_some_and(|p| p.empty()) }
    pub fn playing(&self) -> bool { self.now.as_ref().is_some_and(|p| !p.is_paused() && (self.waiting() || !p.empty())) }
    pub fn position(&self) -> Duration { self.from + self.now.as_ref().map(|p| p.get_pos()).unwrap_or_default() }

    pub fn restart(&mut self) -> Result<(), String> { self.begin(Duration::ZERO, true) }

    /// Play or pause; from the top when the song is over or lost its output.
    pub fn toggle(&mut self) -> Result<(), String> {
        let over = self.finished();
        match &self.now {
            Some(_) if over => self.begin(Duration::ZERO, true)?,
            Some(p) if p.is_paused() => p.play(),
            Some(p) => p.pause(),
            None => self.begin(Duration::ZERO, true)?,
        }
        Ok(())
    }

    pub fn seek(&mut self, to: Duration) {
        let Some(p) = self.now.clone() else { return };
        if let Some(Sound::Long(_)) = self.song { let _ = self.begin(to, !p.is_paused()); return }
        // waits for the sound thread, so never on the window's own thread
        thread::spawn(move || p.try_seek(to));
    }

    pub fn set_volume(&mut self, level: f32) {
        self.volume = level * level; // ears hear loudness on a curve
        if let Some(p) = &self.now { p.set_volume(self.volume) }
    }
}
