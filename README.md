<p align="center">
  <img src="assets/icon/icon.svg" width="112" alt="">
</p>

<h1 align="center">Kinocta</h1>

<p align="center">
  A fast Jellyfin app for Windows, written in Rust.
</p>

<p align="center">
  <a href="https://github.com/noorshikalgar/kinocta/releases/latest"><b>Download</b></a>
  &nbsp;·&nbsp;
  <a href="https://noorshikalgar.github.io/kinocta/">Website</a>
  &nbsp;·&nbsp;
  <a href="#build-it-yourself">Build it yourself</a>
</p>

![The Home page](site/img/home.webp)

Kinocta plays films and shows from your own [Jellyfin](https://jellyfin.org) server in a native Windows app.

## Why Rust

- **Starts fast.** The window is open about 0.3 seconds after the click.
- **Native.** A compiled program, with no browser inside. The setup file is 41 MB, video engine included.
- **Smooth.** The graphics card draws the interface, and only the rows on screen are drawn, so long lists scroll well.

## Features

- **Original quality.** The mpv engine plays your files as they are, with video decoding on the graphics card.
- **HDR.** HDR10, HLG and Dolby Vision films. They are shown in HDR when it is on in Windows, and in normal colours when it is not.
- **Playback details.** What is playing, what the server converts and why, and the original file. One button copies it all.
- **Debug console.** `F12` shows what your server gives for a film or episode, and what goes wrong. Switch it on in Settings.
- **Several servers and people.** Everybody stays signed in. Switch at the top of the window.
- **Lower quality when you need it.** 1080p, 720p or 480p for a slow connection, made by your server while you watch.
- **Pictures on the seek bar**, if your server has made them.
- **Media keys.** Play, pause, next and previous on your keyboard, also when Kinocta is in the background.
- **Subtitles and audio.** Change track, subtitle size and timing while you watch. The choice is remembered for each show and film.
- **Next episode.** A card at the credits, skip recap and intro, and the episode list inside the player.
- **Keep watching while you look around.** `Esc` puts the film in a small bar, or in a small window that stays in front. Drag the window anywhere, change its size, shrink it to a bar, or push it off the side of the screen.
- **Your pace.** Speed from 0.75× to 2×, a sleep timer, and chapters on the seek bar.
- **Actors and collections.** Everything somebody is in, and films that belong together.
- **Home.** What you are watching, the next episodes and what is new.
- **Library.** Search, sorting, genres, and a button that hides what you have watched.
- **Shows.** Each show opens at your next episode. Jump to any episode by number.
- **Your languages.** Audio and subtitles in the order you like them, for everything, or for one show or film.
- **Watchlist.** Its own page, for films, shows, one season or a single episode. An empty one gets suggestions.
- **Sign in** with Quick Connect or a password. Servers on your network are found for you.

| | |
|---|---|
| ![A show with its seasons and episodes](site/img/show.webp) | ![Subtitles panel over the film](site/img/subtitles.webp) |
| ![All films](site/img/films.webp) | ![Episodes panel in the player](site/img/episodes.webp) |

<sub>The films, shows and people in these pictures are invented.</sub>

## Install

1. Download `Kinocta-Setup` from the [latest release](https://github.com/noorshikalgar/kinocta/releases/latest) and open it. It installs for your user only and does not need an administrator.
2. The setup file is not signed, so Windows may show a warning. Choose **More info**, then **Run anyway**.
3. Choose your server or type its address, then sign in.

You need 64-bit Windows 10 or 11.

## Keys in the player

| Key | |
|---|---|
| `Space` or `K` | Play or pause |
| `←` `→` | 10 seconds back, 30 seconds forward |
| `↑` `↓` | Louder, quieter |
| `M` | Sound off |
| `F` | Full screen |
| `E` `A` `C` `Q` `I` | Episodes, audio, subtitles, quality, file details |
| `N` `P` | Next episode, previous episode |
| `S` | Skip the recap or intro, if your server knows where it is |
| `Page Up` `Page Down` | Chapter back, chapter on |
| `[` `]` | Slower, faster |
| `T` | Speed and sleep timer |
| `W` | Small window |
| `Esc` | Close the panel, leave full screen, then go back to the library |

On the other pages: `Ctrl+K` search, `Alt+←` back, `F5` refresh.

## Privacy

- No tracking and no ads. Kinocta talks to your own server.
- Kept on the computer: your sign-ins and your settings. The keys to your accounts are in Windows Credential Manager.
- Kept on your server: your place, watchlist and language choices.
- Updates: Kinocta asks GitHub for the newest version only when you press the button, or at every start if you switch that on.

## Not there yet

- No music, photos or live TV.
- Windows only.

## Build it yourself

You need [Rust](https://rustup.rs) (the right version is picked for you), the Visual Studio C++ build tools, and a recent `libmpv-2.dll` for 64-bit Windows (see [mpv.io](https://mpv.io/installation/)) in the `vendor` folder.

```powershell
cargo run --release
```

To run the tests:

```powershell
cargo test
```

To make the setup file, with Python and [NSIS](https://nsis.sourceforge.io) installed:

```powershell
pwsh tools/pack.ps1
```

<details>
<summary>How the pictures were made</summary>

`tools/demo` draws an invented library and serves it like a Jellyfin server on your own computer. It needs Python with Pillow, and Microsoft Edge.

```powershell
python tools/demo/art.py target/demo
python tools/demo/server.py target/demo 8098
```

Then type `127.0.0.1:8098` as the server in Kinocta. Playing needs a video named `film.mkv` in `target/demo`.

</details>

## Thanks to

[Jellyfin](https://jellyfin.org), [mpv](https://mpv.io) (the video engine, used under the LGPL), [GPUI](https://www.gpui.rs) from Zed, and [Lucide](https://lucide.dev) for the icons.

Kinocta is not made by or connected to the Jellyfin project.

## Licence

[GPL-3.0](LICENSE). You may use, change and share Kinocta. Versions you share must stay open under the same licence.
