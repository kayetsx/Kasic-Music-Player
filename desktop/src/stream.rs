//! Long songs and mixes, played while they load: YouTube also cuts them into pieces of a few seconds (an HLS list).
use crate::yt;
use rodio::{Decoder, Source};
use std::{collections::VecDeque, io::{Error, Read, Result as Io, Seek, SeekFrom}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering::Relaxed}, mpsc}, thread, time::Duration};

/// Pieces loaded ahead of the one playing: about a minute.
const AHEAD: usize = 12;
/// Pieces kept, so small jumps need no loading.
const KEEP: usize = 40;

pub struct Pieces { list: Vec<(Duration, String)>, kept: Mutex<VecDeque<(usize, Arc<[u8]>)>> }

impl Pieces {
    /// `list`: how long each piece is, and where.
    pub fn new(list: Vec<(Duration, String)>) -> Self {
        let mut at = Duration::ZERO;
        let list = list.into_iter().map(|(long, url)| { let start = at; at += long; (start, url) }).collect();
        Pieces { list, kept: Default::default() }
    }

    fn piece_at(&self, at: Duration) -> usize { self.list.partition_point(|(start, _)| *start <= at).saturating_sub(1) }

    fn get(&self, i: usize) -> Result<Arc<[u8]>, String> {
        if let Some((_, data)) = self.kept.lock().unwrap().iter().find(|(n, _)| *n == i) { return Ok(data.clone()) }
        let data: Arc<[u8]> = yt::piece(&self.list[i].1)?.into();
        let mut kept = self.kept.lock().unwrap();
        if kept.len() >= KEEP { kept.pop_front(); }
        kept.push_back((i, data.clone()));
        Ok(data)
    }

    /// The sound from `at` on. Loading goes on behind it until `stop`; `trouble` hears why if it can't.
    pub fn open(self: Arc<Self>, at: Duration, stop: Arc<AtomicBool>, trouble: Arc<Mutex<Option<String>>>) -> Result<impl Source + Send + 'static, String> {
        let first = self.piece_at(at);
        let skip = at.saturating_sub(self.list.get(first).ok_or("YouTube sent no audio Kasic can play for this song.")?.0);
        let now = self.get(first)?;
        let (send, got) = mpsc::sync_channel(AHEAD);
        let halt = stop.clone();
        thread::spawn(move || for i in first + 1..self.list.len() {
            let mut tries = 0;
            let data = loop {
                if halt.load(Relaxed) { return }
                match self.get(i) {
                    Ok(d) => break d,
                    // wait for the internet as long as it takes
                    Err(e) if e == yt::OFFLINE => {}
                    Err(e) if tries == 3 => { *trouble.lock().unwrap() = Some(e); return }
                    Err(_) => tries += 1,
                }
                thread::sleep(Duration::from_secs(1));
            };
            if send.send(data).is_err() { return }
        });
        let reader = Reader { now, at: 0, got: Mutex::new(got), stop };
        let sound = Decoder::builder().with_data(reader).with_seekable(false).with_hint("aac").build().map_err(|_| "Kasic can't read this song's audio.")?;
        Ok(sound.skip_duration(skip))
    }
}

/// The pieces as one stream. Waits for the next one, but never after `stop`: the sound output waits with it.
struct Reader { now: Arc<[u8]>, at: usize, got: Mutex<mpsc::Receiver<Arc<[u8]>>>, stop: Arc<AtomicBool> }

impl Read for Reader {
    fn read(&mut self, out: &mut [u8]) -> Io<usize> {
        while self.at == self.now.len() {
            if self.stop.load(Relaxed) { return Ok(0) }
            match self.got.get_mut().unwrap().recv_timeout(Duration::from_millis(50)) {
                Ok(next) => (self.now, self.at) = (next, 0),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
        let n = out.len().min(self.now.len() - self.at);
        out[..n].copy_from_slice(&self.now[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// Only asked for because rodio wants the trait; jumping opens the stream anew.
impl Seek for Reader {
    fn seek(&mut self, _: SeekFrom) -> Io<u64> { Err(Error::other("this stream only goes forward")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn finds_the_piece() {
        let p = Pieces::new([7.0, 6.0, 5.5].map(|s| (Duration::from_secs_f64(s), String::new())).into());
        for (at, i) in [(0.0, 0), (6.9, 0), (7.0, 1), (13.5, 2), (999.0, 2)] { assert_eq!(p.piece_at(Duration::from_secs_f64(at)), i, "{at}") }
    }
    #[test] fn reads_across_pieces_and_stops() {
        let (send, got) = mpsc::sync_channel(3);
        for d in [&b"cd"[..], b"", b"e"] { send.send(d.into()).unwrap() }
        let stop = Arc::new(AtomicBool::new(false));
        let mut r = Reader { now: b"ab"[..].into(), at: 0, got: Mutex::new(got), stop: stop.clone() };
        let mut five = [0; 5];
        r.read_exact(&mut five).unwrap();
        assert_eq!(&five, b"abcde");
        stop.store(true, Relaxed); // the sender still lives: without the stop this would wait forever
        assert_eq!(r.read(&mut five).unwrap(), 0);
    }
}
