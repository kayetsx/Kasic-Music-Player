//! The equalizer, mono sound, the key, and the switch to karaoke: what's done to every song on its way out. Changes are heard at once.
use crate::karaoke::Track;
use rodio::{ChannelCount, SampleRate, Source, source::SeekError};
use std::{f32::consts::TAU, sync::{Arc, Mutex, atomic::{AtomicU32, Ordering::Relaxed}}, time::Duration};

/// The middle of each band, in Hz.
pub const BANDS: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
/// The most a band goes up or down, in dB.
pub const MOST: f32 = 12.0;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Tune {
    pub bands: [f32; 10], pub mono: bool,
    /// without the singer (karaoke.rs)
    pub karaoke: bool,
    /// half tones up or down, at the same speed
    pub key: i32,
}

type Playing = (Arc<[u8]>, Arc<Track>);

/// Set by the window, read by the sound thread.
#[derive(Default)]
pub struct Shared {
    tune: Mutex<Tune>, version: AtomicU32,
    /// what plays now, and its version without the singer
    pub song: Mutex<Option<Playing>>,
}

impl Shared {
    pub fn set(&self, tune: Tune) { *self.tune.lock().unwrap() = tune; self.version.fetch_add(1, Relaxed); }
    pub fn karaoke(&self) -> bool { self.tune.lock().unwrap().karaoke }
}

/// One band for one channel: a peaking filter, as in Robert Bristow-Johnson's Audio EQ Cookbook.
#[derive(Clone, Default)]
struct Band { b: [f32; 3], a: [f32; 2], past: [f32; 2] }

impl Band {
    fn shape(&mut self, hz: f32, db: f32, rate: f32) {
        let (sin, cos) = (TAU * hz / rate).sin_cos();
        // an octave wide
        let (gain, wide) = (10f32.powf(db / 40.0), sin / (2.0 * 1.41));
        let a0 = 1.0 + wide / gain;
        self.b = [(1.0 + wide * gain) / a0, -2.0 * cos / a0, (1.0 - wide * gain) / a0];
        self.a = [-2.0 * cos / a0, (1.0 - wide / gain) / a0];
    }
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.past[0];
        self.past = [self.b[1] * x - self.a[0] * y + self.past[1], self.b[2] * x - self.a[1] * y];
        y
    }
}

/// Changes the key of sound as it passes: reads a few hundredths of a second behind, faster or slower than it comes,
/// and now and then jumps to where the wave looks the same.
struct Key { past: Vec<f32>, channels: usize, at: usize, behind: f32, fade: usize, old: f32 }

impl Key {
    const SIZE: usize = 8192;
    /// how far it reads behind, and how long a jump and the sound compared for it are, in moments
    const NEAR: f32 = 600.0;
    const FAR: f32 = 2600.0;
    const JOIN: usize = 512;

    fn new(channels: usize) -> Self { Key { past: vec![0.0; Self::SIZE * channels], channels, at: 0, behind: 1600.0, fade: 0, old: 0.0 } }

    fn read(&self, behind: f32, channel: usize) -> f32 {
        let (whole, part) = (behind as usize, behind.fract());
        let get = |b: usize| self.past[(self.at + Self::SIZE - b) % Self::SIZE * self.channels + channel];
        get(whole) * (1.0 - part) + get(whole + 1) * part
    }

    /// Where the sound is most like it is at `from`, between `low` and `high` behind.
    fn alike(&self, from: usize, low: usize, high: usize) -> usize {
        let get = |b: usize| (0..self.channels).map(|c| self.past[(self.at + Self::SIZE - b) % Self::SIZE * self.channels + c]).sum::<f32>();
        let here: Vec<f32> = (0..Self::JOIN).step_by(4).map(|i| get(from + i)).collect();
        let fits = |b: usize| {
            let (mut same, mut loud) = (0.0, 1e-6);
            for (i, x) in here.iter().enumerate() { let y = get(b + i * 4); same += x * y; loud += y * y }
            same / f32::sqrt(loud)
        };
        let best = |from: usize, to: usize, step: usize| (from..=to).step_by(step).map(|b| (b, fits(b))).max_by(|a, b| a.1.total_cmp(&b.1)).map_or(from, |b| b.0);
        // roughly, then exactly
        let rough = best(low, high, 6);
        best(rough.saturating_sub(5).max(low), (rough + 5).min(high), 1)
    }

    fn run(&mut self, frame: &mut [f32], speed: f32) {
        self.at = (self.at + 1) % Self::SIZE;
        self.past[self.at * self.channels..][..frame.len()].copy_from_slice(frame);
        if speed == 1.0 { return }
        self.behind += 1.0 - speed;
        self.old += 1.0 - speed;
        if self.fade == 0 && !(Self::NEAR..=Self::FAR).contains(&self.behind) {
            self.old = self.behind;
            let here = self.behind.clamp(1.0, 4000.0);
            let (low, high) = if here < Self::NEAR { (here as usize + 400, here as usize + 1700) } else { (here as usize - 1700, here as usize - 400) };
            self.behind = self.alike(here as usize, low, high) as f32 + here.fract();
            self.fade = Self::JOIN;
        }
        let old = self.fade as f32 / Self::JOIN as f32;
        for (c, x) in frame.iter_mut().enumerate() {
            *x = self.read(self.behind, c);
            if self.fade > 0 { *x += (self.read(self.old.max(0.0), c) - *x) * old }
        }
        self.fade = self.fade.saturating_sub(1);
    }
}

/// Moments a fade takes: a twentieth of a second.
const FADE: usize = 2205;

pub struct Tuned<S> {
    from: S, shared: Arc<Shared>, seen: Option<u32>, mono: bool,
    /// where this is in the song, in moments, and how far it has faded to the version without the singer
    track: Option<Arc<Track>>, karaoke: bool, at: usize, gone: f32,
    /// the changed key, its speed, and how far it has faded in
    key: Key, speed: f32, shift: bool, changed: f32,
    /// turned down by as much as the bands boost, so loud songs don't crackle
    level: f32,
    /// for each channel, the bands in use
    bands: Vec<Vec<Band>>,
    /// one moment's sound, a sample for each channel, and how many of them are out
    frame: Vec<f32>, out: usize,
}

impl<S: Source> Tuned<S> {
    pub fn new(from: S, shared: Arc<Shared>, track: Option<Arc<Track>>) -> Self { let key = Key::new(from.channels().get() as usize); Tuned { from, shared, seen: None, mono: false, track, karaoke: false, at: 0, gone: 0.0, key, speed: 1.0, shift: false, changed: 0.0, level: 1.0, bands: vec![], frame: vec![], out: 0 } }

    fn read_tune(&mut self) {
        let version = self.shared.version.load(Relaxed);
        if self.seen == Some(version) { return }
        self.seen = Some(version);
        let tune = *self.shared.tune.lock().unwrap();
        let (rate, channels) = (self.from.sample_rate().get() as f32, self.from.channels().get() as usize);
        // a band above what the song can hold would make noise
        let used = |i: usize| BANDS[i] < rate * 0.45;
        if tune.bands.iter().all(|db| *db == 0.0) { self.bands.clear() } else {
            self.bands.resize_with(channels, || vec![Band::default(); BANDS.len()]);
            for band in &mut self.bands { for (i, b) in band.iter_mut().enumerate() { b.shape(BANDS[i], if used(i) { tune.bands[i] } else { 0.0 }, if used(i) { rate } else { BANDS[i] * 4.0 }) } }
        }
        (self.mono, self.karaoke) = (tune.mono, tune.karaoke && channels == 2);
        // back in the song's own key, the old one fades out at its own speed
        if tune.key != 0 { self.speed = 2f32.powf(tune.key as f32 / 12.0) }
        self.shift = tune.key != 0;
        self.level = 10f32.powf(-tune.bands.iter().fold(0f32, |a, b| a.max(*b)) / 20.0);
    }
}

impl<S: Source> Iterator for Tuned<S> {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.out == self.frame.len() {
            self.read_tune();
            let channels = self.from.channels().get() as usize;
            self.frame.clear();
            self.frame.extend(self.from.by_ref().take(channels));
            self.out = 0;
            if let Some(track) = &self.track {
                track.at.store(self.at, Relaxed);
                // fades out before a part that isn't there yet
                let rest = if self.karaoke || self.gone > 0.0 { track.get(self.at) } else { None };
                let ahead = self.karaoke && rest.is_some() && track.get(self.at + FADE).is_some();
                self.gone = if rest.is_none() { 0.0 } else { (self.gone + if ahead { 1.0 } else { -1.0 } / FADE as f32).clamp(0.0, 1.0) };
                if let Some(rest) = rest { for (x, r) in self.frame.iter_mut().zip(rest) { *x += (r - *x) * self.gone } }
            }
            self.at += 1;
            if self.frame.len() == channels {
                let own = self.changed < 1.0 || !self.shift;
                let before = if own { self.frame.clone() } else { vec![] };
                self.changed = (self.changed + if self.shift { 1.0 } else { -1.0 } / FADE as f32).clamp(0.0, 1.0);
                self.key.run(&mut self.frame, if self.changed > 0.0 { self.speed } else { 1.0 });
                for (x, b) in self.frame.iter_mut().zip(before) { *x = b + (*x - b) * self.changed }
            }
            if self.mono && !self.frame.is_empty() { let all = self.frame.iter().sum::<f32>() / self.frame.len() as f32; self.frame.fill(all) }
            for (x, bands) in self.frame.iter_mut().zip(&mut self.bands) { *x = bands.iter_mut().fold(*x * self.level, |x, b| b.run(x)) }
        }
        let x = self.frame.get(self.out).copied();
        self.out += x.is_some() as usize;
        x
    }
}

impl<S: Source> Source for Tuned<S> {
    // a song keeps its rate and channels from start to end
    fn current_span_len(&self) -> Option<usize> { None }
    fn channels(&self) -> ChannelCount { self.from.channels() }
    fn sample_rate(&self) -> SampleRate { self.from.sample_rate() }
    fn total_duration(&self) -> Option<Duration> { self.from.total_duration() }
    fn try_seek(&mut self, to: Duration) -> Result<(), SeekError> {
        self.from.try_seek(to)?;
        // what was left of the old place
        self.frame.clear();
        self.out = 0;
        (self.at, self.gone) = ((to.as_secs_f64() * self.from.sample_rate().get() as f64) as usize, 0.0);
        self.key.past.fill(0.0);
        for b in self.bands.iter_mut().flatten() { b.past = [0.0; 2] }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;

    /// How loud a tone comes out, against how it went in: left and right.
    fn heard(hz: f32, tune: Tune) -> [f32; 2] {
        let wave = |i: usize| 0.5 * (TAU * hz * i as f32 / 48000.0).sin();
        let shared = Arc::new(Shared::default());
        shared.set(tune);
        let sound = SamplesBuffer::new(ChannelCount::new(2).unwrap(), SampleRate::new(48000).unwrap(), (0..48000).flat_map(|i| [wave(i), 0.0]).collect::<Vec<_>>());
        let out: Vec<f32> = Tuned::new(sound, shared, None).collect();
        assert_eq!(out.len(), 96000);
        [0, 1].map(|side| out[48000..].iter().skip(side).step_by(2).fold(0f32, |a, x| a.max(x.abs())) / 0.5)
    }
    fn near(a: f32, b: f32) -> bool { (a - b).abs() < 0.03 }

    #[test] fn bands_change_their_own_sound() {
        assert_eq!(heard(1000.0, Tune::default()).map(|x| near(x, 1.0)), [true, false]);
        let mut cut = Tune::default();
        cut.bands[5] = -12.0;
        assert!(near(heard(1000.0, cut)[0], 0.25) && near(heard(60.0, cut)[0], 1.0));
        // a boost turns the rest down instead of going over the top
        let mut boost = Tune::default();
        boost.bands[5] = 12.0;
        assert!(near(heard(1000.0, boost)[0], 1.0) && near(heard(60.0, boost)[0], 0.25));
    }
    #[test] fn karaoke_plays_what_is_ready() {
        use crate::karaoke::PART;
        let (track, shared) = (Arc::new(Track::default()), Arc::new(Shared::default()));
        // the singer is gone from the second part only
        track.fill(1, vec![[0; 2]; PART]);
        shared.set(Tune { karaoke: true, ..Default::default() });
        let sound = SamplesBuffer::new(ChannelCount::new(2).unwrap(), SampleRate::new(44100).unwrap(), vec![0.5f32; PART * 6]);
        let mut tuned = Tuned::new(sound, shared, Some(track));
        let out: Vec<f32> = tuned.by_ref().step_by(2).collect();
        assert_eq!((out[PART - 1], out[PART + FADE + 9], out[2 * PART - FADE - 9], out[2 * PART + 9]), (0.5, 0.0, 0.0, 0.5));
        assert!(out.windows(2).all(|w| (w[1] - w[0]).abs() < 0.001), "no clicks");
        // after a jump it's in the right place at once
        tuned.try_seek(Duration::from_secs_f64((PART + 9) as f64 / 44100.0)).unwrap();
        assert_eq!(tuned.step_by(2).nth(FADE + 9), Some(0.0));
    }
    #[test] fn another_key_at_the_same_speed() {
        for key in [-6, -2, 1, 5] {
            let shared = Arc::new(Shared::default());
            shared.set(Tune { key, ..Default::default() });
            let wave = |i: usize| 0.5 * (TAU * 220.0 * i as f32 / 44100.0).sin();
            let sound = SamplesBuffer::new(ChannelCount::new(2).unwrap(), SampleRate::new(44100).unwrap(), (0..88200).flat_map(|i| [wave(i); 2]).collect::<Vec<_>>());
            let out: Vec<f32> = Tuned::new(sound, shared, None).step_by(2).collect();
            assert_eq!(out.len(), 88200);
            let heard = &out[44100..];
            let hz = heard.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32;
            let want = 220.0 * 2f32.powf(key as f32 / 12.0);
            assert!((hz - want).abs() < want * 0.01, "{key}: {hz} Hz, not {want}");
            // whole waves joined to whole waves: never quiet, never a click
            assert!(heard.chunks(441).all(|c| c.iter().fold(0f32, |a, x| a.max(x.abs())) > 0.42), "{key} drops");
            assert!(heard.windows(2).all(|w| (w[1] - w[0]).abs() < 0.03), "{key} clicks");
        }
    }
    #[test] fn mono_reaches_both_ears() {
        let [left, right] = heard(500.0, Tune { mono: true, ..Default::default() });
        assert!(near(left, 0.5) && near(right, 0.5));
    }
}
