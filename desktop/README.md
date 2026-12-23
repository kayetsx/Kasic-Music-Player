# Kasic for desktop

Kasic for Windows, written in Rust: YouTube Music in black and white, light or dark, with or without an account.
Home, Explore, search, albums, playlists and artists; a queue that goes on with similar songs; lyrics that follow along.

- **Sign in** (optional) with Google's own page, for your playlists, liked songs and history. The sign-in stays on this PC, encrypted by Windows for your user.
- **Downloads** play without internet.
- **Listen together** with friends on PC or phone: start a session, or paste an invite.
- **Romanize** and **Translate** in the lyrics add lines in Latin letters or in Windows' language. Latin letters are made on this PC, also offline. Translations come from [Unison](https://unison.betterlyrics.org) when it has them, the rest from Google Translate. The lyrics are sent there only while Translate is on, and the answer is kept on this PC, so a song is asked for once.

- **Karaoke** takes the singer out, and **Chords** shows the chords above the lyrics and how to hold them on a guitar. Both work on this PC, from the sound itself. Karaoke downloads its model once (42 MB): UVR_MDXNET_3_9662 from Ultimate Vocal Remover, run the way [ytm-rs](https://github.com/grapedjuice/ytm-rs) does.
- **Key** moves a song and its chords up or down by half tones, at the same speed.
- **Settings** (Ctrl + ,): autoplay, the sound output, mono, a ten-band equalizer, the lyrics' size, hiding explicit songs, the theme, downloads and more.

Settings, likes and downloads are in `%LOCALAPPDATA%\Kasic`.

| Keys | |
|---|---|
| Space | play or pause |
| Ctrl + ← / → | previous or next song |
| Ctrl + F | search |
| Ctrl + , | settings |
| Alt + ← / → | back or forward |
| F5 | reload the page |
| Esc | close the lyrics or settings |

The keyboard's media keys work too, and Windows shows the song beside the volume and on the lock screen.

Right-click a song, or use its ··· button, for Play next, Add to queue and Download.

## Build

```
cargo build --release      # target/release/kasic-desktop.exe
cargo test                 # add -- --ignored for the tests that need the internet
makensis installer.nsi     # target/Kasic-<version>-setup.exe, needs NSIS 3
```

`kasic-desktop.exe` needs `WebView2Loader.dll` beside it; the installer brings it along.

Without the Windows SDK, use Rust's own linker: `rustup override set stable-x86_64-pc-windows-gnu`, with MinGW's `windres` on the PATH for the icon.

`src/yt.rs` talks to YouTube Music, `src/lyrics.rs` finds lyrics, `src/player.rs` plays, `src/tune.rs` is the equalizer, `src/chords.rs` hears the chords, `src/karaoke.rs` takes the singer out, `src/invites.rs` takes invites from the browser, `src/http2.rs` asks Google Translate, `src/art.rs` loads covers, `src/account.rs` and `src/signin.rs` handle the Google sign-in, `src/session.rs` is Listen together, `src/store.rs` keeps files on this PC, `src/ui.rs` and `src/ui/settings.rs` draw the window and `src/main.rs` ties them together.

Lyrics come from [Unison](https://unison.betterlyrics.org) (word by word, credited under each song as it asks), LRCLIB or YouTube Music.

Latin letters come from [lyric-romanizer](https://github.com/thedavidweng/lyric-romanizer) (MIT) and the libraries it brings together, with kuromoji's Japanese dictionary (Apache-2.0, see `assets/romanizer/dict/NOTICE.md`). It is JavaScript and runs in a hidden page: `src/romanizer.rs`. Its source is in `romanizer/`; after a change there, run `npm install`, `npm test` and `npm run build` in that folder.

Icons: [Phosphor Icons](https://phosphoricons.com) (MIT), packed as a font in `assets/icons.ttf`. GPL-3.0, like the Android app.
