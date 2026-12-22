//! The equalizer and mono sound: what's done to every song on its way out. Changes are heard at once.
use rodio::{ChannelCount, SampleRate, Source, source::SeekError};
use std::{f32::consts::TAU, sync::{Arc, Mutex, atomic::{AtomicU32, Ordering::Relaxed}}, time::Duration};

/// The middle of each band, in Hz.
pub const BANDS: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
/// The most a band goes up or down, in dB.
pub const MOST: f32 = 12.0;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Tune { pub bands: [f32; 10], pub mono: bool }

/// Set by the window, read by the sound thread.
#[derive(Default)]
pub struct Shared { tune: Mutex<Tune>, version: AtomicU32 }

impl Shared {
    pub fn set(&self, tune: Tune) { *self.tune.lock().unwrap() = tune; self.version.fetch_add(1, Relaxed); }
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

pub struct Tuned<S> {
    from: S, shared: Arc<Shared>, seen: Option<u32>, mono: bool,
    /// turned down by as much as the bands boost, so loud songs don't crackle
    level: f32,
    /// for each channel, the bands in use
    bands: Vec<Vec<Band>>,
    /// one moment's sound, a sample for each channel, and how many of them are out
    frame: Vec<f32>, out: usize,
}

impl<S: Source> Tuned<S> {
    pub fn new(from: S, shared: Arc<Shared>) -> Self { Tuned { from, shared, seen: None, mono: false, level: 1.0, bands: vec![], frame: vec![], out: 0 } }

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
        self.mono = tune.mono;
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
        let out: Vec<f32> = Tuned::new(sound, shared).collect();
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
    #[test] fn mono_reaches_both_ears() {
        let [left, right] = heard(500.0, Tune { mono: true, ..Default::default() });
        assert!(near(left, 0.5) && near(right, 0.5));
    }
}
