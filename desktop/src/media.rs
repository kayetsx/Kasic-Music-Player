//! Windows' own media controls: the keyboard's media keys, and the song beside the volume and on the lock screen.
use crate::yt::{self, Song};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
use std::time::{Duration, Instant};
use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub struct Media { controls: MediaControls, song: Option<(u64, Duration)>, state: Option<(bool, Duration, Instant)> }

impl Media {
    /// None where Windows has no media controls; Kasic plays without them.
    pub fn new(window: &impl HasWindowHandle, hear: impl Fn(MediaControlEvent) + Send + 'static) -> Option<Self> {
        let RawWindowHandle::Win32(h) = window.window_handle().ok()?.as_raw() else { return None };
        let mut controls = MediaControls::new(PlatformConfig { display_name: "Kasic", dbus_name: "kasic", hwnd: Some(h.hwnd.get() as *mut _) }).ok()?;
        controls.attach(hear).ok()?;
        Some(Media { controls, song: None, state: None })
    }

    /// Call often: Windows only hears about changes.
    pub fn show(&mut self, id: u64, song: &Song, length: Duration, playing: bool, at: Duration) {
        if self.song != Some((id, length)) {
            (self.song, self.state) = (Some((id, length)), None);
            // Windows would also open files and network shares
            let cover = song.thumb.as_deref().map(|u| yt::sized(u, 360)).filter(|u| u.starts_with("https://"));
            let _ = self.controls.set_metadata(MediaMetadata { title: Some(&song.title), artist: Some(&song.artist), album: None, cover_url: cover.as_deref(), duration: (!length.is_zero()).then_some(length) });
        }
        if !moved(self.state, playing, at) { return }
        self.state = Some((playing, at, Instant::now()));
        let progress = Some(MediaPosition(at));
        let _ = self.controls.set_playback(if playing { MediaPlayback::Playing { progress } } else { MediaPlayback::Paused { progress } });
    }
}

/// Whether the song isn't where Windows believes it to be.
fn moved(told: Option<(bool, Duration, Instant)>, playing: bool, at: Duration) -> bool {
    let Some((was, from, when)) = told else { return true };
    let expected = if was { from + when.elapsed() } else { from };
    was != playing || expected.abs_diff(at) > Duration::from_millis(1500)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn tells_only_changes() {
        let s = Duration::from_secs;
        let told = Some((true, s(10), Instant::now() - s(5)));
        assert!(!moved(told, true, s(15)) && moved(told, true, s(40)) && moved(told, false, s(15)) && moved(None, true, s(0)));
        assert!(!moved(Some((false, s(10), Instant::now() - s(5))), false, s(10)));
    }
}
