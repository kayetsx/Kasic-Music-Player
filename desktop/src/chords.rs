//! The chords of a song, heard from its sound on this PC: how strong each of the twelve notes is, moment by moment, and the major or minor chord that fits.
//! shortcut: major and minor only, and songs tuned to A = 440 Hz; add sevenths or find the tuning if listeners miss them
use crate::player;
use rodio::Source;
use std::{f32::consts::TAU, sync::Arc, time::Duration};

/// 0 to 11 is major from C up, 12 to 23 minor; None where no chord stands out.
pub type Chord = Option<u8>;

/// The same chord, `key` half tones up or down.
pub fn moved(c: u8, key: i32) -> u8 { c / 12 * 12 + (c as i32 % 12 + key).rem_euclid(12) as u8 }
pub fn name(c: u8) -> String { format!("{}{}", ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"][c as usize % 12], if c >= 12 { "m" } else { "" }) }

/// How a chord is held on a guitar, from the low E string up: the fret (-1: not played, 0: open) and the finger (1 to 4, 0: none).
pub fn shape(c: u8) -> ([i8; 6], [u8; 6]) {
    const X: i8 = -1;
    let bar = |frets: [i8; 6], by: i8| frets.map(|f| if f < 0 { X } else { f + by });
    match c {
        0 => ([X, 3, 2, 0, 1, 0], [0, 3, 2, 0, 1, 0]),
        2 => ([X, X, 0, 2, 3, 2], [0, 0, 0, 1, 3, 2]),
        4 => ([0, 2, 2, 1, 0, 0], [0, 2, 3, 1, 0, 0]),
        7 => ([3, 2, 0, 0, 0, 3], [2, 1, 0, 0, 0, 3]),
        9 => ([X, 0, 2, 2, 2, 0], [0, 0, 1, 2, 3, 0]),
        14 => ([X, X, 0, 2, 3, 1], [0, 0, 0, 2, 3, 1]),
        16 => ([0, 2, 2, 0, 0, 0], [0, 2, 3, 0, 0, 0]),
        21 => ([X, 0, 2, 2, 1, 0], [0, 0, 2, 3, 1, 0]),
        // the rest are E or A shapes behind a barre
        5 | 6 | 8 => (bar([0, 2, 2, 1, 0, 0], c as i8 - 4), [1, 3, 4, 2, 1, 1]),
        17..=20 => (bar([0, 2, 2, 0, 0, 0], c as i8 - 16), [1, 3, 4, 1, 1, 1]),
        1 | 3 | 10 | 11 => (bar([X, 0, 2, 2, 2, 0], (c as i8 + 3) % 12), [0, 1, 2, 3, 4, 1]),
        _ => (bar([X, 0, 2, 2, 1, 0], (c as i8 - 9) % 12), [0, 1, 3, 4, 2, 1]),
    }
}

/// When each chord starts.
pub fn listen(song: Arc<[u8]>) -> Result<Vec<(Duration, Chord)>, String> {
    let sound = player::decode(song)?;
    let (rate, channels) = (sound.sample_rate().get(), sound.channels().get() as usize);
    // nothing above 2 kHz is needed: a quarter of the samples is enough
    let less = (rate / 11025).max(1) as usize;
    let (mut low, mut sum, mut n) = (vec![], 0.0, 0);
    for x in sound { sum += x; n += 1; if n == less * channels { low.push(sum / n as f32); (sum, n) = (0.0, 0) } }
    Ok(find(&low, rate as f32 / less as f32))
}

const WINDOW: usize = 4096;
const STEP: usize = 2048;

fn find(sound: &[f32], rate: f32) -> Vec<(Duration, Chord)> {
    let fade: Vec<f32> = (0..WINDOW).map(|i| 0.5 - 0.5 * (TAU * i as f32 / WINDOW as f32).cos()).collect();
    // E2 to B5
    let notes: Vec<(usize, f32)> = (40..84).map(|n| (n, 2.0 * (TAU * 440.0 * 2f32.powf((n as f32 - 69.0) / 12.0) / rate).cos())).collect();
    let mut fits: Vec<[f32; 25]> = vec![];
    for part in sound.windows(WINDOW).step_by(STEP) {
        let part: Vec<f32> = part.iter().zip(&fade).map(|(x, f)| x * f).collect();
        let (mut all, mut bass) = ([0f32; 12], [0f32; 12]);
        for &(note, turn) in &notes {
            // Goertzel's way to hear one note
            let (a, b) = part.iter().fold((0f32, 0f32), |(a, b), x| (x + turn * a - b, a));
            // the root of it: a loud note doesn't hide the others
            let loud = (a * a + b * b - turn * a * b).max(0.0).sqrt().sqrt();
            all[note % 12] += loud;
            if note < 53 { bass[note % 12] += loud }
        }
        fits.push(fit(all, bass));
    }
    follow(&fits).into_iter().enumerate().fold(vec![], |mut out: Vec<(Duration, Chord)>, (i, c)| {
        // heard in the middle of its window
        if out.last().is_none_or(|l| l.1 != c) { out.push((Duration::from_secs_f32(if i == 0 { 0.0 } else { (i * STEP + WINDOW / 2 - STEP / 2) as f32 / rate }), c)) }
        out
    })
}

/// How well each chord fits, -1 to 1; the last is for no chord at all.
fn fit(all: [f32; 12], bass: [f32; 12]) -> [f32; 25] {
    let even = |v: [f32; 12]| { let mid = v.iter().sum::<f32>() / 12.0; let v = v.map(|x| x - mid); let size = v.iter().map(|x| x * x).sum::<f32>().sqrt(); v.map(|x| if size > 0.02 { x / size } else { 0.0 }) };
    let (all, bass) = (even(all), even(bass));
    std::array::from_fn(|c| {
        if c == 24 { return 0.35 }
        let (root, third) = (c % 12, if c < 12 { 4 } else { 3 });
        // three notes of twelve, evened out the same way
        (all[root] + all[(root + third) % 12] + all[(root + 7) % 12]) / 1.5 + 0.15 * bass[root]
    })
}

/// The likeliest way through: a chord stays until another fits clearly better for a while (Viterbi).
fn follow(fits: &[[f32; 25]]) -> Vec<Chord> {
    const CHANGE: f32 = 1.5;
    let (mut score, mut from) = ([0f32; 25], vec![]);
    let best = |s: &[f32; 25]| (0..25).max_by(|a, b| s[*a].total_cmp(&s[*b])).unwrap();
    for f in fits {
        let top = best(&score);
        let came: [usize; 25] = std::array::from_fn(|c| if score[c] >= score[top] - CHANGE { c } else { top });
        let high = score[top];
        score = std::array::from_fn(|c| score[c].max(high - CHANGE) - high + f[c]);
        from.push(came);
    }
    let mut at = best(&score);
    let mut out: Vec<Chord> = from.iter().rev().map(|came| { let c = at; at = came[c]; (c < 24).then_some(c as u8) }).collect();
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn hears_chords() {
        let rate = 11025.0;
        let hz = |n: i32| 440.0 * 2f32.powf((n as f32 - 69.0) / 12.0);
        // C, Am, F, G for two seconds each, every note with overtones, then silence
        let sound: Vec<f32> = [[48, 52, 55], [45, 48, 52], [53, 57, 60], [43, 47, 50]].iter().flat_map(|notes| (0..22050).map(move |i| {
            notes.iter().map(|n| (1..5).map(|k| (TAU * hz(n + 12) * k as f32 * i as f32 / rate).sin() / k as f32).sum::<f32>()).sum::<f32>() * 0.1
        })).chain([0.0; 22050]).collect();
        let heard = find(&sound, rate);
        assert_eq!(heard.iter().map(|h| h.1.map_or("-".into(), name)).collect::<Vec<_>>(), ["C", "Am", "F", "G", "-"], "{heard:?}");
        for (h, at) in heard.iter().zip([0.0, 2.0, 4.0, 6.0, 8.0]) { assert!((h.0.as_secs_f32() - at).abs() < 0.35, "{heard:?}") }
    }
    #[test] fn shapes_play_their_chord() {
        for c in 0..24 {
            let (frets, fingers) = shape(c);
            let mut notes: Vec<i32> = frets.iter().zip([40, 45, 50, 55, 59, 64]).filter(|(f, _)| **f >= 0).map(|(f, open)| (open + *f as i32) % 12).collect();
            let root = c as i32 % 12;
            assert_eq!(notes[0], root, "{} starts on its own note", name(c));
            notes.sort(); notes.dedup();
            let mut want = [root, (root + if c < 12 { 4 } else { 3 }) % 12, (root + 7) % 12];
            want.sort();
            assert_eq!(notes, want, "{}", name(c));
            let held: Vec<i8> = frets.into_iter().filter(|f| *f > 0).collect();
            assert!(held.iter().max().unwrap() - held.iter().min().unwrap() < 4 && frets.iter().zip(fingers).all(|(f, by)| (*f > 0) == (by > 0)), "{}", name(c));
        }
    }
    /// Let It Be: C G Am F, over and over.
    #[test] #[ignore] fn live_chords() {
        let page = crate::yt::open(&crate::yt::Place::Search("the beatles let it be remastered 2009".into(), 0)).unwrap();
        let song = page.shelves.iter().flat_map(|s| &s.items).find_map(|i| i.song()).unwrap();
        let start = std::time::Instant::now();
        let heard = listen(crate::yt::audio(&song.id).unwrap().0.into()).unwrap();
        let mut long = std::collections::HashMap::new();
        for w in heard.windows(2) { *long.entry(w[0].1.map_or("-".into(), name)).or_insert(0.0) += (w[1].0 - w[0].0).as_secs_f32() }
        let all: f32 = long.values().sum();
        let ours: f32 = ["C", "G", "Am", "F"].iter().filter_map(|c| long.get(*c)).sum();
        println!("{} in {:?}: {}", song.title, start.elapsed(), heard.iter().take(24).map(|h| format!("{:.1} {}", h.0.as_secs_f32(), h.1.map_or("-".into(), name))).collect::<Vec<_>>().join(", "));
        assert!(ours / all > 0.75, "{long:?}");
    }
}
