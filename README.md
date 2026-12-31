<p align="center">
  <img src="assets/icon/icon.svg" width="112" alt="">
</p>

<h1 align="center">Kinocta</h1>

<p align="center">
  A fast Jellyfin app for Windows, Mac and Linux, written in Rust.
</p>

<p align="center">
  <a href="https://github.com/noorshikalgar/kinocta/releases/latest"><b>Download</b></a>
  &nbsp;·&nbsp;
  <a href="https://noorshikalgar.github.io/kinocta/">Website</a>
  &nbsp;·&nbsp;
  <a href="#build-it-yourself">Build it yourself</a>
</p>

![The Home page](site/img/home.webp)

Kinocta plays films and shows from your own [Jellyfin](https://jellyfin.org) server in a native app for Windows, macOS and Linux.

## Why Rust

- **Starts fast.** On a Windows desktop PC the window is open about 0.3 seconds after the click.
- **Native.** A compiled program, with no browser inside. The download is about 40 MB or less, video engine included.
- **Smooth.** The graphics card draws the interface, and only the rows on screen are drawn, so long lists scroll well.

## Features

- **Original quality.** The mpv engine plays your files as they are, with video decoding on the graphics card.
- **HDR.** HDR10, HLG and Dolby Vision films. They are shown in HDR when it is on in Windows, and in normal colours when it is not. On a Mac and on Linux they are always shown in normal colours.
- **Playback details.** What is playing, what the server converts and why, and the original file. One button copies it all.
- **Debug console.** `F12` shows what your server gives for a film or episode, and what goes wrong. Switch it on in Settings.
- **Several servers and people.** Everybody stays signed in. Switch at the top of the window.
- **Lower quality when you need it.** 1080p, 720p or 480p for a slow connection, made by your server while you watch.
- **Pictures on the seek bar**, if your server has made them.
- **Media keys.** Play, pause, next and previous on your keyboard, also when Kinocta is in the background.
- **Subtitles and audio.** Change track, subtitle size and timing while you watch. All lines stay at the bottom, or go where the file puts them. The choice is remembered for each show and film.
- **Next episode.** A card at the credits, skip recap and intro, and the episode list inside the player, grouped by season.
- **Keep watching while you look around.** `Esc` puts the film in a small bar, or in a small window that stays in front. Seek in it, drag the window anywhere, change its size, shrink it to a bar, or push it off the side of the screen.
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

### Windows

1. Download `Kinocta-Setup` from the [latest release](https://github.com/noorshikalgar/kinocta/releases/latest) and open it. It installs for your user only and does not need an administrator.
2. The setup file is not signed, so Windows may show a warning. Choose **More info**, then **Run anyway**.
3. Choose your server or type its address, then sign in.

You need 64-bit Windows 10 or 11.

### Mac

1. Download `Kinocta-…-macOS-arm64.dmg` from the [latest release](https://github.com/noorshikalgar/kinocta/releases/latest), open it, and drag Kinocta to **Applications**.
2. The app is not signed with an Apple developer account, so macOS stops it the first time. Open it once, then go to **System Settings → Privacy & Security** and choose **Open Anyway**.
3. macOS asks if Kinocta may find devices on your local network. Allow it, or it cannot reach a server in your home.
4. Choose your server or type its address, then sign in.

You need a Mac with Apple silicon (M1 or newer) and macOS 15 or newer. After an update macOS can ask again for your password, to let the new version read your sign-in from the Keychain.

### Linux

1. Download `kinocta_…_amd64.deb` from the [latest release](https://github.com/noorshikalgar/kinocta/releases/latest).
2. Open it with your software centre, or install it in a terminal: `sudo apt install ./kinocta_*_amd64.deb`. The video engine (`libmpv2`) comes from your system.
3. Start Kinocta from your list of programs. Choose your server or type its address, then sign in.

You need a 64-bit PC with Ubuntu 24.04, Debian 13, or something newer made from them, and a graphics card with Vulkan. On a Wayland desktop Kinocta runs through XWayland, so that the small window can stay in front. Your sign-in is kept in the password store of the desktop, like GNOME Keyring or KWallet. Without one you sign in at every start.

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

On the other pages: `Ctrl+K` search, `Alt+←` back, `F5` refresh. On a Mac: `Cmd+K`, `Cmd+[` and `Cmd+R`.

## Privacy

- No tracking and no ads. Kinocta talks to your own server.
- Kept on the computer: your sign-ins and your settings. The keys to your accounts are in Windows Credential Manager, in the Keychain on a Mac, or in the password store of a Linux desktop.
- Kept on your server: your place, watchlist and language choices.
- Updates: Kinocta asks GitHub for the newest version only when you press the button, or at every start if you switch that on.

## Not there yet

- No music, photos or live TV.
- No HDR output on the Mac and on Linux.
- No version for Intel Macs, and none for Linux on ARM.

## Build it yourself

You need [Rust](https://rustup.rs) (the right version is picked for you).

**Windows:** also the Visual Studio C++ build tools, and a recent `libmpv-2.dll` for 64-bit Windows (see [mpv.io](https://mpv.io/installation/)) in the `vendor` folder.

**Mac:** also Xcode, for its compilers, and the video engine from [Homebrew](https://brew.sh): `brew install mpv`.

**Linux:** also these packages of Ubuntu or Debian:

```bash
sudo apt install build-essential clang cmake pkg-config libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libfontconfig-dev libdbus-1-dev libmpv2
```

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

To make the Mac app and its disk image:

```bash
brew install mpv dylibbundler librsvg
tools/pack-mac.sh
```

To make the Linux package, with `dpkg-dev`, `librsvg2-bin` and Python installed:

```bash
tools/pack-linux.sh
```

GitHub makes the Mac and Linux versions too: the workflows `mac` and `linux` test and pack them for every pull request, and add them to every release.

<details>
<summary>How the pictures were made</summary>

`tools/demo` draws an invented library and serves it like a Jellyfin server on your own computer. It needs Python with Pillow, and Microsoft Edge (or Chrome on a Mac).

```powershell
python tools/demo/art.py target/demo
python tools/demo/server.py target/demo 8098
```

Then type `127.0.0.1:8098` as the server in Kinocta. Playing needs a video named `film.mkv` in `target/demo`.

</details>

## Thanks to

[Jellyfin](https://jellyfin.org), [mpv](https://mpv.io) (the video engine, used under the LGPL on Windows and the GPL on the Mac; on Linux it is the one of your system), [GPUI](https://www.gpui.rs) from Zed, and [Lucide](https://lucide.dev) for the icons.

Kinocta is not made by or connected to the Jellyfin project.

## Licence

[GPL-3.0](LICENSE). You may use, change and share Kinocta. Versions you share must stay open under the same licence.
