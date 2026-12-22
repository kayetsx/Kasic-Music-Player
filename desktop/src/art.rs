use crate::yt;
use eframe::egui::{self, ColorImage, Rect, TextureHandle, pos2, vec2};
use std::{cell::RefCell, collections::HashMap, sync::{Arc, Mutex, mpsc}, thread};

const KEEP: usize = 200;
const BLUR: &str = "blur ";

pub struct Art {
    ask: mpsc::Sender<String>,
    got: mpsc::Receiver<(String, Option<TextureHandle>)>,
    cache: RefCell<HashMap<String, Option<TextureHandle>>>,
}

impl Art {
    pub fn new(ctx: &egui::Context) -> Self {
        let (ask, jobs) = mpsc::channel::<String>();
        let (done, got) = mpsc::channel();
        let jobs = Arc::new(Mutex::new(jobs));
        for _ in 0..6 {
            let (jobs, done, ctx) = (jobs.clone(), done.clone(), ctx.clone());
            thread::spawn(move || loop {
                let Ok(url) = jobs.lock().unwrap().recv() else { return };
                let tex = load(&url).map(|i| ctx.load_texture(&url, i, egui::TextureOptions::LINEAR));
                if done.send((url, tex)).is_err() { return }
                ctx.request_repaint();
            });
        }
        Art { ask, got, cache: Default::default() }
    }

    fn texture(&self, url: String) -> Option<TextureHandle> {
        let mut cache = self.cache.borrow_mut();
        cache.extend(self.got.try_iter());
        if let Some(t) = cache.get(&url) { return t.clone() }
        if cache.len() >= KEEP { cache.clear() }
        cache.insert(url.clone(), None);
        let _ = self.ask.send(url);
        None
    }

    /// Covers that didn't come may be asked for again.
    pub fn retry(&self) { self.cache.borrow_mut().retain(|_, t| t.is_some()) }

    pub fn blurred(&self, url: &str) -> Option<TextureHandle> { self.texture(format!("{BLUR}{}", yt::sized(url, 120))) }

    /// Fills an area with the cover, blurred and dark enough for white text.
    pub fn backdrop(&self, ui: &egui::Ui, url: &str, rect: Rect) {
        let Some(tex) = self.blurred(url) else { return };
        let side = rect.size().max_elem();
        let uv = Rect::from_center_size(pos2(0.5, 0.5), rect.size() / side);
        egui::Image::from_texture((tex.id(), rect.size())).uv(uv).paint_at(ui, rect);
    }

    /// Draws a cover, or a quiet square until it's here.
    pub fn paint(&self, ui: &egui::Ui, url: Option<&str>, rect: Rect, round: bool) {
        if !ui.is_rect_visible(rect) { return }
        let radius = if round { rect.width() / 2.0 } else if rect.width() > 230.0 { 6.0 } else { 4.0 };
        ui.painter().rect_filled(rect, radius, crate::ui::blank());
        let Some(url) = url else { return };
        let px = if rect.width() < 80.0 { 120 } else if rect.width() < 260.0 { 360 } else { 544 }; // the sizes YouTube Music asks for: Google never answers for some others
        let tex = self.texture(yt::sized(url, px));
        let near = crate::ui::glide(ui.ctx(), egui::Id::unique((url, px)), tex.is_some(), 0.25);
        let Some(tex) = tex else { return };
        // video stills are wide: show their middle
        let size = tex.resolution_vec2();
        let side = size.min_elem();
        let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(side / size.x, side / size.y));
        egui::Image::from_texture((tex.id(), rect.size())).uv(uv).corner_radius(radius as u8).tint(egui::Color32::WHITE.gamma_multiply(near)).paint_at(ui, rect);
    }
}

fn load(url: &str) -> Option<ColorImage> {
    let blur = url.strip_prefix(BLUR);
    let bytes = yt::HTTP.get(blur.unwrap_or(url)).call().ok()?.body_mut().read_to_vec().ok()?;
    // a cover can come from someone in a session: a huge picture must not eat this PC's memory
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(4096), Some(4096), Some(96 << 20));
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let img = if img.width().max(img.height()) > 1280 { img.thumbnail(1280, 1280) } else { img }.into_rgba8();
    let img = if blur.is_some() {
        let mut soft = image::imageops::blur(&image::imageops::thumbnail(&img, 48, 48), 7.0);
        // the same calm brightness for a white cover and a black one, so white text always reads
        let mean = soft.pixels().map(|p| p.0[..3].iter().map(|c| *c as f32).sum::<f32>() / 3.0).sum::<f32>() / (48.0 * 48.0);
        let peak = soft.pixels().flat_map(|p| p.0[..3].to_vec()).max().unwrap_or(0) as f32;
        let level = (50.0 / mean.max(1.0)).min(95.0 / peak.max(1.0)).min(2.5);
        for p in soft.pixels_mut() { for c in &mut p.0[..3] { *c = (*c as f32 * level) as u8 } }
        soft
    } else { img };
    Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img))
}
