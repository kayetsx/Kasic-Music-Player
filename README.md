# Kasic

A free, black-and-white music player for Windows and Android that plays YouTube Music. Search, play, sing along with synced lyrics and keep songs offline. No ads, no clutter: the album covers are the only colour.

**Website:** [kasic.kaye.my.id](https://kasic.kaye.my.id) · **Download:** [latest release](https://github.com/kayetsx/Kasic-Music-Player/releases/latest)

<p>
  <img src="https://kasic.kaye.my.id/img/home.webp" width="200" alt="Home">
  <img src="https://kasic.kaye.my.id/img/album.webp" width="200" alt="Album">
  <img src="https://kasic.kaye.my.id/img/player2.webp" width="200" alt="Player">
  <img src="https://kasic.kaye.my.id/img/lyrics.webp" width="200" alt="Lyrics">
  <img src="https://kasic.kaye.my.id/img/together_host.webp" width="200" alt="Listen together">
</p>
<p>
  <img src="https://kasic.kaye.my.id/img/pc_home.webp" width="500" alt="Home on Windows">
  <img src="https://kasic.kaye.my.id/img/pc_lyrics.webp" width="500" alt="Romanized lyrics on Windows">
</p>

## Features

This is the Android app. What the Windows app does, and how to build it, is in [desktop/README.md](desktop/README.md).

- **Search** songs, artists, albums and playlists, with filters, suggestions and recent searches
- **Explore** new releases, charts, moods and genres
- **Synced lyrics** that follow the song line by line (Unison, LRCLIB, YouTube Music)
- **Romanize and Translate**: a line in Latin letters, made on the phone, and one in your phone's language under each lyric line
- **Karaoke and Chords**: takes the singer out of any song, and shows the guitar chords above the words with how to hold them. Both are made on the phone; Karaoke downloads its model once (30 MB). **Key** moves a song and its chords higher or lower, at the same speed
- **Downloads** for offline listening, with live progress, started again if Android closes the app
- **Listen together**: share an invite link and play the same song at the same moment on several phones. The host chooses who gets in (or lets anyone with the link in), and guests can add songs to the host's queue
- **Up next** queue: drag to reorder, remove songs, radio keeps it going
- **Sleep timer**: 15 to 60 minutes, or the end of the song
- **Likes and library**: optional Google sign-in for your playlists and liked songs
- **Dark, light or system** theme
- Background playback with lock-screen and notification controls
- Swipe the player cover to skip, or down to close

## Install

**Windows** 10 or later, 64-bit: get the setup file from [Releases](https://github.com/kayetsx/Kasic-Music-Player/releases/latest) and open it. Windows may warn about an app it doesn't know: More info, then Run anyway.

**Android**: Kasic isn't on the Play Store. Download the APK from [Releases](https://github.com/kayetsx/Kasic-Music-Player/releases/latest) on your phone, open it, and allow installs from your browser if Android asks. Needs Android 8.0 or newer.

From a computer, with USB debugging on:

```sh
adb install -r kasic-0.5.3.apk
```

## Build

Needs JDK 17 and the Android SDK (API 35).

```sh
git clone https://github.com/kayetsx/Kasic-Music-Player.git
cd Kasic-Music-Player
./gradlew assembleDebug
```

The APK lands in `app/build/outputs/apk/debug/`.

## Desktop

Kasic for Windows, written in Rust, is in [`desktop/`](desktop/README.md).

## How it works

| Part | Where |
|---|---|
| Browsing, search, likes (YouTube Music's InnerTube API) | `InnerTube.kt` |
| Turning a song into an audio stream (visionOS client, signed-in TV client, NewPipe Extractor as fallback) | `YtMusic.kt` |
| Signature challenge, solved with yt-dlp's EJS solver in Android's JavaScript sandbox | `Solver.kt`, `assets/ejs` |
| Playback, notification and stream cache (Media3 ExoPlayer) | `PlaybackService.kt` |
| Downloads and sleep timer | `Downloads.kt` |
| Lyrics | `Lyrics.kt`, `Extras.kt` (Latin letters and translations) |
| Listen together: the app side, and the small WebSocket relay that passes play state between phones (no audio goes through it) | `Session.kt`, `relay/` |
| Update notice (reads `version.json` on the website) | `MainActivity.kt` |
| Screens (Jetpack Compose) | `MainActivity.kt`, `Screens.kt` |
| Colours and fonts | `Theme.kt` |


## Contributing

Issues and pull requests are welcome. Keep changes small and focused, and check that `./gradlew testDebugUnitTest assembleDebug` passes (for the Windows app: `cargo test` in `desktop/`). Some ideas:

- HLS fallback for networks where YouTube cuts stream files short
- Translations

## License

[GPL-3.0](LICENSE). Bundled: NewPipe Extractor (GPL-3.0), yt-dlp EJS solver (Unlicense), Schibsted Grotesk and IBM Plex Mono (SIL Open Font License).

Kasic is an unofficial client. It is not made by, affiliated with or endorsed by YouTube or Google. YouTube and YouTube Music are trademarks of Google LLC.
