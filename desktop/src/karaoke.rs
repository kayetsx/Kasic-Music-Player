//! Karaoke: the song without its singer. An MDX-Net model finds the voice on this PC, a few seconds ahead of the player, and what's left is played.
//! The model runs in a second Kasic (`--karaoke`), so its memory goes back to Windows when karaoke is off, and a graphics driver that fails takes only that one down.
//! After Sing in ytm-rs (github.com/grapedjuice/ytm-rs, GPL-3.0); the model is UVR_MDXNET_3_9662 from Ultimate Vocal Remover: half the work of Kim_Vocal_2, and as clean on the songs we compared.
use crate::{player, store, tune::Shared, yt};
use ort::{session::{Session, builder::GraphOptimizationLevel}, value::Tensor};
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex, num_complex::Complex32};
use rodio::Source;
use std::{f32::consts::TAU, io::{self, Read, Write}, os::windows::process::CommandExt, path::PathBuf, process::{Child, Command, Stdio}, sync::{Arc, Mutex, OnceLock, atomic::{AtomicU8, AtomicUsize, Ordering::Relaxed}}, thread, time::{Duration, Instant}};
use windows_sys::{Wdk::Graphics::Direct3D::{D3DKMT_SCHEDULINGPRIORITYCLASS_IDLE, D3DKMTSetProcessSchedulingPriorityClass}, Win32::{Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash}, System::Threading::GetCurrentProcess}};

pub const FLAG: &str = "--karaoke";
/// What the model was trained on.
const RATE: u32 = 44100;
const FFT: usize = 6144;
const HOP: usize = 1024;
const BINS: usize = 2048;
const TIMES: usize = 256;
/// What the model hears at once, in moments (a sample for each ear).
const HEARD: usize = HOP * (TIMES - 1);
/// It's unsure at both ends: those come from the parts beside this one.
const EDGE: usize = HOP * 8;
/// A part of a song: 5.5 seconds.
pub const PART: usize = HEARD - 2 * EDGE;
const AHEAD: usize = 8;
const HIDDEN: u32 = 0x0800_0000; // CREATE_NO_WINDOW
const CALM: u32 = 0x0000_4000; // BELOW_NORMAL_PRIORITY_CLASS

const MODEL: (&str, &str, &str) = ("UVR_MDXNET_3_9662.onnx", "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/UVR_MDXNET_3_9662.onnx", "e02220e80d8253f4c2209f8924298b2b686bbdf2868b788ff5500fb9bd94aadc");
const RUNTIME: (&str, &str, &str) = ("runtime.zip", "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime.directml/1.24.4/microsoft.ml.onnxruntime.directml.1.24.4.nupkg", "57e9f11b73437bef7a309496135d4c1f96b1a8e9ddba60013fa27bfc1d788681");
const DLL: &str = "onnxruntime.dll";
/// Both downloads together, in bytes.
const SIZE: usize = 29_704_436 + 12_458_649;

fn dir() -> PathBuf { store::dir().join("karaoke") }
pub fn installed() -> bool { dir().join(MODEL.0).exists() && dir().join(DLL).exists() }

/// One song without its singer, as far as it's done.
pub struct Track {
    parts: Vec<OnceLock<Box<[[i16; 2]]>>>,
    /// where the player is, in moments
    pub at: AtomicUsize,
}

impl Default for Track { fn default() -> Self { Track { parts: (0..200).map(|_| OnceLock::new()).collect(), at: AtomicUsize::new(0) } } } // over 15 minutes: longer songs aren't kept whole

impl Track {
    pub fn get(&self, at: usize) -> Option<[f32; 2]> { Some(self.parts.get(at / PART)?.get()?.get(at % PART)?.map(|x| x as f32 / 32768.0)) }
    pub fn ready(&self) -> bool { self.parts.get(self.at.load(Relaxed) / PART).is_none_or(|p| p.get().is_some()) }
    #[cfg(test)] pub fn fill(&self, part: usize, sound: Vec<[i16; 2]>) { let _ = self.parts[part].set(sound.into()); }
}

/// How much of the download is here, in percent; 100 when there's nothing to wait for.
pub static GOT: AtomicU8 = AtomicU8::new(100);

/// Works for as long as karaoke is on, on whatever song plays.
pub fn run(shared: &Shared) -> Result<(), String> {
    // off and on again: the one that's still here goes on
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if !shared.karaoke() { return Ok(()) }
    if !installed() {
        let done = install(&|| shared.karaoke());
        GOT.store(100, Relaxed);
        done?;
        if !installed() { return Ok(()) } // switched off meanwhile
    }
    let mut helper = Helper::start(true).or_else(|_| Helper::start(false))?;
    while shared.karaoke() {
        let song = shared.song.lock().unwrap().clone();
        let Some((data, track)) = song else { thread::sleep(Duration::from_millis(200)); continue };
        let current = || shared.karaoke() && shared.song.lock().unwrap().as_ref().is_some_and(|s| Arc::ptr_eq(&s.1, &track));
        let sound = player::decode(data)?;
        if (sound.sample_rate().get(), sound.channels().get()) != (RATE, 2) { return Err("Karaoke doesn't work with this song's sound.".into()) }
        let (mut song, mut left) = (Vec::<[i16; 2]>::new(), None);
        for (i, x) in sound.enumerate() {
            let x = (x.clamp(-1.0, 1.0) * 32767.0) as i16;
            match left.take() { None => left = Some(x), Some(l) => song.push([l, x]) }
            if i % 1_000_000 == 0 && !current() { break }
        }
        while current() {
            let now = track.at.load(Relaxed) / PART;
            let last = song.len().div_ceil(PART).min(track.parts.len());
            let Some(part) = (now..last.min(now + AHEAD)).find(|p| track.parts[*p].get().is_none()) else { thread::sleep(Duration::from_millis(100)); continue };
            let from = part * PART;
            let began = Instant::now();
            let heard: Vec<[f32; 2]> = (0..HEARD).map(|i| (from + i).checked_sub(EDGE).and_then(|i| song.get(i)).map_or([0.0; 2], |m| m.map(|x| x as f32 / 32768.0))).collect();
            let voice = match helper.voice(&heard) {
                Ok(v) => v,
                // the graphics card gave up: the processor can do it too
                Err(_) if helper.card => { helper = Helper::start(false)?; continue }
                Err(e) => return Err(e),
            };
            let rest = (EDGE..EDGE + PART.min(song.len() - from)).map(|i| [0, 1].map(|ear| ((heard[i][ear] - voice[i][ear]).clamp(-1.0, 1.0) * 32767.0) as i16)).collect();
            let _ = track.parts[part].set(rest);
            // far enough ahead of the player: half of the time is for the rest of the PC
            if part > now + 1 { thread::sleep(began.elapsed()) }
        }
    }
    Ok(())
}

/// Downloads the model and what runs it, once, and checks that both are what they should be.
fn install(wanted: &dyn Fn() -> bool) -> Result<(), String> {
    let failed = |e: &dyn std::fmt::Display| format!("Karaoke couldn't be downloaded: {e}");
    std::fs::create_dir_all(dir()).map_err(|e| failed(&e))?;
    let mut before = 0;
    let _ = std::fs::remove_file(dir().join("Kim_Vocal_2.onnx")); // 0.4.0's
    for (name, url, sum, there) in [(MODEL.0, MODEL.1, MODEL.2, MODEL.0), (RUNTIME.0, RUNTIME.1, RUNTIME.2, DLL)] {
        if dir().join(there).exists() { continue }
        let mut from = yt::HTTP.get(url).config().timeout_global(Some(Duration::from_secs(3600))).build().call().map_err(|e| failed(&e))?.into_body().into_reader();
        let (mut data, mut some) = (vec![], vec![0; 1 << 16]);
        loop {
            GOT.store(((before + data.len()) * 99 / SIZE).min(99) as u8, Relaxed);
            if !wanted() { return Ok(()) }
            let n = from.read(&mut some).map_err(|e| failed(&e))?;
            if n == 0 { break }
            data.extend_from_slice(&some[..n]);
            if data.len() > SIZE { break }
        }
        before += data.len();
        if sha256(&data) != sum { return Err(failed(&"the file arrived damaged. Try again")) }
        // under its own name only once it's whole
        let new = dir().join("new");
        std::fs::write(&new, &data).and_then(|_| std::fs::rename(&new, dir().join(name))).map_err(|e| failed(&e))?;
    }
    if installed() { return Ok(()) }
    let zip = dir().join(RUNTIME.0);
    let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("System32/tar.exe");
    let out = Command::new(tar).arg("-xf").arg(&zip).arg("-C").arg(dir()).args(["--strip-components", "3", "runtimes/win-x64/native/onnxruntime.dll"]).creation_flags(HIDDEN).status();
    let _ = std::fs::remove_file(zip);
    if !out.is_ok_and(|s| s.success()) || !installed() { return Err(failed(&"Windows couldn't unpack it")) }
    Ok(())
}

fn sha256(data: &[u8]) -> String {
    let mut out = [0u8; 32];
    // SAFETY: both lengths are the buffers' own, and the input is under 4 GB
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    out.iter().map(|b| format!("{b:02x}")).collect()
}

/// The second Kasic, that runs the model.
struct Helper { child: Child, card: bool }
impl Drop for Helper { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }

impl Helper {
    /// On the graphics card, or on half of the processor.
    fn start(card: bool) -> Result<Self, String> {
        let failed = |_| "Karaoke couldn't start.".to_string();
        let child = Command::new(std::env::current_exe().map_err(failed)?).arg(FLAG).arg(if card { "card" } else { "processor" }).arg(dir())
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(HIDDEN | CALM).spawn().map_err(failed)?;
        let mut helper = Helper { child, card };
        // it says one byte once the model is loaded
        helper.child.stdout.as_mut().unwrap().read_exact(&mut [0]).map_err(failed)?;
        Ok(helper)
    }
    fn voice(&mut self, heard: &[[f32; 2]]) -> Result<Vec<[f32; 2]>, String> {
        send(self.child.stdin.as_mut().unwrap(), heard).and_then(|_| receive(self.child.stdout.as_mut().unwrap())).map_err(|_| "Karaoke stopped working on this PC.".into())
    }
}

fn send(to: &mut impl Write, sound: &[[f32; 2]]) -> io::Result<()> {
    to.write_all(&sound.iter().flatten().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>())?;
    to.flush()
}
fn receive(from: &mut impl Read) -> io::Result<Vec<[f32; 2]>> {
    let mut bytes = vec![0; HEARD * 8];
    from.read_exact(&mut bytes)?;
    let x = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap());
    Ok(bytes.as_chunks::<8>().0.iter().map(|b| [x(&b[..4]), x(&b[4..])]).collect())
}

/// The helper's whole life: ends when Kasic closes its end, or when something fails.
pub fn help(card: bool, dir: PathBuf) -> Option<()> {
    // the screen goes first on the graphics card, or all of Windows stutters. If Windows refuses, karaoke still works
    unsafe { D3DKMTSetProcessSchedulingPriorityClass(GetCurrentProcess(), D3DKMT_SCHEDULINGPRIORITYCLASS_IDLE); } // SAFETY: takes no pointers
    let mut model = Model::load(card, dir).ok()?;
    let (mut from, mut to) = (io::stdin().lock(), io::stdout().lock());
    to.write_all(&[1]).and_then(|_| to.flush()).ok()?;
    loop { let sound = receive(&mut from).ok()?; send(&mut to, &model.voice(&sound).ok()?).ok()? }
}

struct Model { session: Session, there: Arc<dyn RealToComplex<f32>>, back: Arc<dyn ComplexToReal<f32>>, fade: Vec<f32> }

impl Model {
    fn load(card: bool, dir: PathBuf) -> Result<Self, String> {
        let say = |e: &dyn std::fmt::Display| e.to_string();
        let env = ort::init_from(dir.join(DLL)).map_err(|e| say(&e))?.build().map_err(|e| say(&e))?;
        let mut b = Session::builder(&env).map_err(|e| say(&e))?.with_optimization_level(GraphOptimizationLevel::Level3).map_err(|e| say(&e))?.with_dimension_override("batch_size", 1).map_err(|e| say(&e))?;
        b = if card {
            b.with_memory_pattern(false).map_err(|e| say(&e))?.with_parallel_execution(false).map_err(|e| say(&e))?.with_execution_providers([ort::ep::DirectML::default().build().error_on_failure()]).map_err(|e| say(&e))?
        } else {
            let half = thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(2));
            b.with_intra_threads(half).map_err(|e| say(&e))?.with_intra_op_spinning(false).map_err(|e| say(&e))?
        };
        let session = b.commit_from_file(dir.join(MODEL.0)).map_err(|e| say(&e))?;
        let mut plans = RealFftPlanner::new();
        Ok(Model { session, there: plans.plan_fft_forward(FFT), back: plans.plan_fft_inverse(FFT), fade: (0..FFT).map(|i| 0.5 - 0.5 * (TAU * i as f32 / FFT as f32).cos()).collect() })
    }

    /// The voice in HEARD moments of sound. The model sees each ear's spectrum, real and imaginary parts apart: [1, 4, BINS, TIMES].
    fn voice(&mut self, sound: &[[f32; 2]]) -> Result<Vec<[f32; 2]>, String> {
        const LOUDER: f32 = 1.035; // the model's own correction
        let mut seen = vec![0f32; 4 * BINS * TIMES];
        let mut spectrum = self.there.make_output_vec();
        for ear in 0..2 {
            for t in 0..TIMES {
                // mirrored at both ends
                let mut part: Vec<f32> = (0..FFT).map(|i| { let at = ((t * HOP + i) as i64 - FFT as i64 / 2).unsigned_abs() as usize; sound[if at < HEARD { at } else { 2 * (HEARD - 1) - at }][ear] * self.fade[i] }).collect();
                self.there.process(&mut part, &mut spectrum).map_err(|e| e.to_string())?;
                // the lowest three are left out, as in training
                for (bin, v) in spectrum[..BINS].iter().enumerate().skip(3) { seen[(2 * ear * BINS + bin) * TIMES + t] = v.re; seen[((2 * ear + 1) * BINS + bin) * TIMES + t] = v.im; }
            }
        }
        let input = Tensor::from_array(([1usize, 4, BINS, TIMES], seen)).map_err(|e| e.to_string())?;
        let found = self.session.run(ort::inputs![input]).map_err(|e| e.to_string())?;
        let found = found[0].try_extract_tensor::<f32>().map_err(|e| e.to_string())?.1;
        if found.len() != 4 * BINS * TIMES { return Err("not this model's answer".into()) }
        let mut out = vec![[0f32; 2]; HEARD];
        let mut spectrum = self.back.make_input_vec();
        let mut part = self.back.make_output_vec();
        let mut weight = vec![0f32; HEARD];
        for ear in 0..2 {
            for t in 0..TIMES {
                spectrum.fill(Complex32::default());
                for (bin, v) in spectrum[..BINS].iter_mut().enumerate() { *v = Complex32::new(found[(2 * ear * BINS + bin) * TIMES + t], found[((2 * ear + 1) * BINS + bin) * TIMES + t]) }
                spectrum[0].im = 0.0;
                self.back.process(&mut spectrum, &mut part).map_err(|e| e.to_string())?;
                for i in 0..FFT {
                    let Some(at) = (t * HOP + i).checked_sub(FFT / 2).filter(|a| *a < HEARD) else { continue };
                    out[at][ear] += part[i] * self.fade[i] * LOUDER / FFT as f32;
                    if ear == 0 { weight[at] += self.fade[i] * self.fade[i] }
                }
            }
        }
        for (m, w) in out.iter_mut().zip(weight) { *m = m.map(|x| x / w.max(1e-8)) }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn knows_a_damaged_file() { assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"); }
    /// Takes the singer out of a song on this PC: KARAOKE is the folder with the model and the runtime.
    #[test] #[ignore] fn live_karaoke() {
        let dir = PathBuf::from(std::env::var_os("KARAOKE").expect("KARAOKE"));
        let wav = std::fs::read(dir.join("in.wav")).unwrap();
        let mut song: Vec<[f32; 2]> = wav[wav.len() - HEARD * 4..].as_chunks::<4>().0.iter().map(|b| [[b[0], b[1]], [b[2], b[3]]].map(|x| i16::from_le_bytes(x) as f32 / 32768.0)).collect();
        let card = std::env::var_os("PROCESSOR_ONLY").is_none();
        let start = std::time::Instant::now();
        let mut model = Model::load(card, dir.clone()).unwrap();
        let loaded = start.elapsed();
        model.voice(&song).unwrap();
        let start = std::time::Instant::now();
        let voice = model.voice(&song).unwrap();
        println!("card {card}: loaded in {loaded:?}, 5.5 s of song in {:?}", start.elapsed());
        for (m, v) in song.iter_mut().zip(&voice) { *m = [m[0] - v[0], m[1] - v[1]] }
        std::fs::write(dir.join("out.raw"), song.iter().flatten().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>()).unwrap();
    }
    #[test] fn sound_survives_the_pipe() {
        let sound: Vec<[f32; 2]> = (0..HEARD).map(|i| [i as f32, -1.5]).collect();
        let mut bytes = vec![];
        send(&mut bytes, &sound).unwrap();
        assert_eq!(receive(&mut bytes.as_slice()).unwrap(), sound);
    }
}
