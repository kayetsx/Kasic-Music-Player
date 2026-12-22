//! Plays one song from memory. rodio does the decoding and the sound output.
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Source, cpal::ErrorKind};
use std::{io::Cursor, sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}}, thread, time::Duration};

#[derive(Default)]
pub struct Player {
    out: Option<MixerDeviceSink>,
    /// set from the sound thread when the output device is gone (headphones unplugged)
    lost: Arc<AtomicBool>,
    song: Option<Arc<[u8]>>,
    now: Option<Arc<rodio::Player>>,
    volume: f32,
}

pub fn decode(song: Arc<[u8]>) -> Result<impl Source + Send + 'static, String> {
    let len = song.len() as u64;
    let hint = if song.get(4..8) == Some(b"ftyp") { "mp4" } else { "aac" };
    Decoder::builder().with_data(Cursor::new(song)).with_byte_len(len).with_seekable(true).with_hint(hint).build().map_err(|_| "Kasic can't read this song's audio.".into())
}

impl Player {
    pub fn load(&mut self, song: Vec<u8>) -> Result<(), String> {
        self.song = Some(song.into());
        self.begin(Duration::ZERO, true)
    }

    fn begin(&mut self, at: Duration, playing: bool) -> Result<(), String> {
        self.now = None;
        if self.lost.swap(false, Relaxed) { self.out = None }
        if self.out.is_none() {
            let lost = self.lost.clone();
            let mut out = DeviceSinkBuilder::from_default_device()
                .and_then(|b| b.with_error_callback(move |e| if matches!(e.kind(), ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated) { lost.store(true, Relaxed) }).open_sink_or_fallback())
                .map_err(|_| "Windows has no sound output to play on.")?;
            out.log_on_drop(false);
            self.out = Some(out);
        }
        let now = rodio::Player::connect_new(self.out.as_ref().unwrap().mixer());
        now.set_volume(self.volume);
        if !playing { now.pause() }
        now.append(decode(self.song.clone().ok_or("Nothing is loaded.")?)?);
        self.now = Some(Arc::new(now));
        if !at.is_zero() { self.seek(at) }
        Ok(())
    }

    /// Moves to a new output device after the old one went away.
    pub fn recover(&mut self) -> Result<(), String> {
        if !self.lost.load(Relaxed) || self.now.is_none() { return Ok(()) }
        let (at, playing) = (self.position(), self.playing());
        self.begin(at, playing)
    }

    pub fn stop(&mut self) { self.now = None; self.song = None }
    pub fn loaded(&self) -> bool { self.song.is_some() }
    pub fn finished(&self) -> bool { self.now.as_ref().is_some_and(|p| p.empty()) }
    pub fn playing(&self) -> bool { self.now.as_ref().is_some_and(|p| !p.is_paused() && !p.empty()) }
    pub fn position(&self) -> Duration { self.now.as_ref().map(|p| p.get_pos()).unwrap_or_default() }

    pub fn restart(&mut self) -> Result<(), String> { self.begin(Duration::ZERO, true) }

    /// Play or pause; from the top when the song is over or lost its output.
    pub fn toggle(&mut self) -> Result<(), String> {
        match &self.now {
            Some(p) if p.empty() => self.begin(Duration::ZERO, true)?,
            Some(p) if p.is_paused() => p.play(),
            Some(p) => p.pause(),
            None => self.begin(Duration::ZERO, true)?,
        }
        Ok(())
    }

    pub fn seek(&mut self, to: Duration) {
        let Some(p) = self.now.clone() else { return };
        // waits for the sound thread, so never on the window's own thread
        thread::spawn(move || p.try_seek(to));
    }

    pub fn set_volume(&mut self, level: f32) {
        self.volume = level * level; // ears hear loudness on a curve
        if let Some(p) = &self.now { p.set_volume(self.volume) }
    }
}
