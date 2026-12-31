//! The video engine: libmpv, loaded when the first film starts, drawing into
//! a child window of ours, or on a Mac into a layer under the interface.

use std::ffi::{c_char, c_double, c_int, c_void, CStr, CString};
use std::path::PathBuf;

use crate::details::{self, join};
use crate::lang;

/// What happened since the last look.
#[derive(Debug, PartialEq)]
pub enum Event {
    /// The subtitles asked for did not come.
    NoSubtitles(usize),
    Loaded,
    /// There is a picture now.
    Shown,
    Ended,
    Failed(String),
    Number(&'static str, f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub audio: bool,
    pub id: i64,
    pub name: String,
    /// Language and title, to find the same track in the next episode.
    pub key: String,
    pub on: bool,
    /// Only for what a viewer of this language would not understand.
    pub forced: bool,
    /// The address, when it is not inside the file.
    pub beside: Option<String>,
}

/// Marks the answers to `fetch_subtitles`, from this number on.
const FETCH: u64 = 1;

/// Numbers and yes/no values the player page shows.
const WATCHED: [&str; 7] = [
    "time-pos",
    "duration",
    "pause",
    "volume",
    "mute",
    "paused-for-cache",
    "track-list/count",
];

#[repr(C)]
struct RawEvent {
    id: c_int,
    error: c_int,
    user: u64,
    data: *mut c_void,
}

#[repr(C)]
struct RawProperty {
    _name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct RawEnd {
    reason: c_int,
    error: c_int,
}

/// x, y, width, height in real screen dots inside our window.
pub type Rect = (i32, i32, i32, i32);

type Handle = *mut c_void;

struct Calls {
    #[cfg(not(windows))]
    library: &'static libloading::Library,
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    set_option: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(Handle, u64, *const *const c_char) -> c_int,
    get: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    observe: unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int,
    wait: unsafe extern "C" fn(Handle, c_double) -> *mut RawEvent,
    destroy: unsafe extern "C" fn(Handle),
    explain: unsafe extern "C" fn(c_int) -> *const c_char,
}

const FLAG: c_int = 3;
const DOUBLE: c_int = 5;

fn places() -> Vec<PathBuf> {
    let name = if cfg!(windows) {
        "libmpv-2.dll"
    } else if cfg!(target_os = "macos") {
        "libmpv.2.dylib"
    } else {
        "libmpv.so.2"
    };
    let mut l: Vec<PathBuf> = vec![];
    l.extend(std::env::var_os("KINOCTA_MPV").map(PathBuf::from));
    if let Some(d) = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(|e| e.parent())
    {
        l.push(d.join(name));
        // Inside a Mac app the program and its libraries live apart.
        #[cfg(target_os = "macos")]
        l.push(d.join("../Frameworks").join(name));
    }
    if cfg!(debug_assertions) {
        l.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("vendor")
                .join(name),
        );
        #[cfg(target_os = "macos")]
        l.push(PathBuf::from("/opt/homebrew/lib").join(name));
    }
    l.retain(|p| p.is_file());
    // The system knows where its own is.
    #[cfg(target_os = "linux")]
    l.push(PathBuf::from(name));
    l
}

fn calls() -> Option<&'static Calls> {
    static CALLS: std::sync::OnceLock<Option<Calls>> = std::sync::OnceLock::new();
    CALLS
        .get_or_init(|| {
            if cfg!(test) {
                return None;
            }
            places().iter().find_map(|p| unsafe {
                let lib = Box::leak(Box::new(libloading::Library::new(p).ok()?));
                Some(Calls {
                    #[cfg(not(windows))]
                    library: lib,
                    create: *lib.get(b"mpv_create\0").ok()?,
                    initialize: *lib.get(b"mpv_initialize\0").ok()?,
                    set_option: *lib.get(b"mpv_set_option_string\0").ok()?,
                    command: *lib.get(b"mpv_command_async\0").ok()?,
                    get: *lib.get(b"mpv_get_property_string\0").ok()?,
                    free: *lib.get(b"mpv_free\0").ok()?,
                    observe: *lib.get(b"mpv_observe_property\0").ok()?,
                    wait: *lib.get(b"mpv_wait_event\0").ok()?,
                    destroy: *lib.get(b"mpv_terminate_destroy\0").ok()?,
                    explain: *lib.get(b"mpv_error_string\0").ok()?,
                })
            })
        })
        .as_ref()
}

pub struct Mpv {
    c: &'static Calls,
    h: Handle,
    pane: pane::Pane,
}

impl Mpv {
    /// `None` when there is no video library on this computer.
    pub fn new(window: &gpui_kit::Window) -> Option<Self> {
        let c = calls()?;
        let pane = pane::Pane::new(window)?;
        let h = unsafe { (c.create)() };
        if h.is_null() {
            return None;
        }
        let this = Self { c, h, pane };
        #[cfg(windows)]
        for (k, v) in [
            ("wid", this.pane.id().to_string().as_str()),
            ("vo", "gpu-next,gpu"),
        ] {
            this.option(k, v);
        }
        #[cfg(target_os = "linux")]
        for (k, v) in [
            // It paints for us, and we show normal colours.
            ("vo", "libmpv"),
            ("target-prim", "bt.709"),
            ("target-trc", "srgb"),
            ("input-media-keys", "no"),
        ] {
            this.option(k, v);
        }
        #[cfg(target_os = "macos")]
        for (k, v) in [
            // It draws into our layer, in the colours the layer says it has.
            ("vo", "libmpv"),
            ("target-prim", "bt.709"),
            ("target-trc", "srgb"),
            // Our own `media` has them.
            ("input-media-keys", "no"),
        ] {
            this.option(k, v);
        }
        for (k, v) in [
            (
                "hwdec",
                if cfg!(target_os = "linux") {
                    "auto-copy-safe"
                } else {
                    "auto-safe"
                },
            ),
            // HDR goes out as HDR only when Windows shows HDR. Always sending
            // it makes the colours pale on a normal desktop.
            ("target-colorspace-hint", "auto"),
            ("idle", "yes"),
            ("keep-open", "no"),
            ("config", "no"),
            ("terminal", "no"),
            ("ytdl", "no"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("input-cursor", "no"),
            ("cursor-autohide", "no"),
            ("demuxer-max-bytes", "200MiB"),
            ("volume-max", "100"),
        ] {
            this.option(k, v);
        }
        if unsafe { (c.initialize)(h) } < 0 {
            return None;
        }
        #[cfg(not(windows))]
        if !this.pane.connect(c.library, h) {
            return None;
        }
        for (i, name) in WATCHED.iter().enumerate() {
            let name = CString::new(*name).unwrap();
            let yes_no = matches!(name.to_bytes(), b"pause" | b"mute" | b"paused-for-cache");
            let format = if yes_no { FLAG } else { DOUBLE };
            unsafe { (c.observe)(h, i as u64 + 1, name.as_ptr(), format) };
        }
        Some(this)
    }

    fn option(&self, k: &str, v: &str) {
        let (k, v) = (CString::new(k).unwrap(), CString::new(v).unwrap());
        unsafe { (self.c.set_option)(self.h, k.as_ptr(), v.as_ptr()) };
    }

    /// Never waits for the video engine.
    pub fn run(&self, words: &[&str]) {
        self.run_as(0, words);
    }

    /// Fetches subtitles and shows them. `NoSubtitles(n)` comes when it fails.
    pub fn fetch_subtitles(&self, n: usize, url: &str, name: &str, lang: &str) {
        self.run_as(FETCH + n as u64, &["sub-add", url, "select", name, lang]);
    }

    fn run_as(&self, who: u64, words: &[&str]) {
        let own: Vec<CString> = words.iter().filter_map(|w| CString::new(*w).ok()).collect();
        let mut raw: Vec<*const c_char> = own.iter().map(|w| w.as_ptr()).collect();
        raw.push(std::ptr::null());
        unsafe { (self.c.command)(self.h, who, raw.as_ptr()) };
    }

    pub fn set(&self, name: &str, value: &str) {
        self.run(&["set", name, value]);
    }

    /// `authorization` goes in a header, never into the address.
    pub fn open(&self, url: &str, authorization: &str, start: f64) {
        self.run(&["change-list", "http-header-fields", "clr", ""]);
        let header = format!("Authorization: {authorization}");
        self.run(&["change-list", "http-header-fields", "append", &header]);
        self.set("start", &format!("{start:.3}"));
        self.set("pause", "no");
        self.run(&["loadfile", url]);
    }

    fn get(&self, name: &str) -> Option<String> {
        let name = CString::new(name).ok()?;
        unsafe {
            let p = (self.c.get)(self.h, name.as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.c.free)(p.cast());
            Some(s)
        }
    }

    pub fn tracks(&self) -> Vec<Track> {
        let n: usize = self
            .get("track-list/count")
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let mut l = vec![];
        for i in 0..n {
            let g = |k: &str| self.get(&format!("track-list/{i}/{k}"));
            let audio = match g("type").as_deref() {
                Some("audio") => true,
                Some("sub") => false,
                _ => continue,
            };
            let Some(id) = g("id").and_then(|s| s.parse().ok()) else {
                continue;
            };
            let (title, code) = (g("title"), g("lang"));
            let key = format!(
                "{}|{}",
                code.clone().unwrap_or_default(),
                title.clone().unwrap_or_default()
            );
            let lang = code.map(|l| lang::name(&l));
            let mut name = match (title.filter(|t| !t.is_empty()), lang) {
                (Some(t), Some(l)) if t.to_lowercase().contains(&l.to_lowercase()) => t,
                (Some(t), Some(l)) => format!("{l}, {t}"),
                (Some(t), None) => t,
                (None, Some(l)) => l,
                (None, None) => format!("Track {id}"),
            };
            if let Some(n) = g("demux-channel-count").and_then(|s| s.parse::<u32>().ok()) {
                let ch = channels(n);
                if audio && !name.to_lowercase().contains(&ch) {
                    name = format!("{name}, {ch}");
                }
            }
            l.push(Track {
                audio,
                id,
                name,
                key,
                on: g("selected").as_deref() == Some("yes"),
                forced: g("forced").as_deref() == Some("yes"),
                beside: g("external-filename"),
            });
        }
        l
    }

    /// What is playing and how, as (what, value). For the curious.
    pub fn facts(&self) -> Vec<(&'static str, String)> {
        let g = |k: &str| self.get(k).filter(|v| !v.is_empty());
        let n = |k: &str| g(k).and_then(|v| v.parse::<f64>().ok());
        let rate = |k: &str| n(k).filter(|b| *b > 0.).map(details::rate);
        let dolby = g("video-params/colormatrix").is_some_and(|m| m == "dolbyvision");
        let light = g("video-params/gamma").map(|g| match g.as_str() {
            _ if dolby => "Dolby Vision".to_owned(),
            "pq" => "HDR10".to_owned(),
            "hlg" => "HDR (HLG)".into(),
            _ => "SDR".into(),
        });
        let l = vec![
            (
                "How",
                match g("file-format").as_deref() {
                    Some("hls") => "Transcoding: a smaller copy, over HLS".into(),
                    _ => "Direct play: the original file".into(),
                },
            ),
            (
                "Picture",
                join(vec![
                    g("width")
                        .zip(g("height"))
                        .map(|(w, h)| format!("{w} × {h}")),
                    light,
                ]),
            ),
            (
                "Video",
                join(vec![
                    g("video-format").map(|c| codec(&c)),
                    n("container-fps").map(details::frames),
                    rate("video-bitrate"),
                ]),
            ),
            (
                "On screen",
                join(vec![
                    g("osd-width")
                        .zip(g("osd-height"))
                        .map(|(w, h)| format!("{w} × {h}")),
                    g("video-target-params/gamma").map(|g| match g.as_str() {
                        "pq" | "hlg" => "HDR signal".into(),
                        _ => "SDR signal".into(),
                    }),
                    n("display-fps").map(|f| format!("{f:.0} Hz")),
                ]),
            ),
            (
                "Decoded by",
                match g("hwdec-current").filter(|h| h != "no") {
                    Some(h) => format!("Graphics card ({h})"),
                    None => "Processor".into(),
                },
            ),
            (
                "Sound",
                join(vec![
                    g("audio-codec-name").map(|c| codec(&c)),
                    n("audio-params/channel-count").map(|c| channels(c as u32)),
                    n("audio-params/samplerate").map(|r| format!("{} kHz", r / 1e3)),
                    rate("audio-bitrate"),
                ]),
            ),
            (
                "Loaded ahead",
                n("demuxer-cache-duration").map_or(String::new(), |s| match s {
                    s if s < 90. => format!("{s:.0} s"),
                    s => format!("{:.0} min", s / 60.),
                }),
            ),
            (
                "Arriving at",
                // Nothing arrives when enough is loaded.
                n("cache-speed").map_or(String::new(), |b| match b {
                    b if b < 1e3 => "Enough is loaded".into(),
                    b => details::rate(b * 8.),
                }),
            ),
            (
                "Frames lost",
                match (n("frame-drop-count"), n("decoder-frame-drop-count")) {
                    (Some(a), Some(b)) if b > 0. => {
                        format!("{a} on screen, {b} while decoding")
                    }
                    (a, _) => a.map_or(String::new(), |a| a.to_string()),
                },
            ),
            (
                "Sound is off by",
                n("avsync").map_or(String::new(), |s| format!("{:.0} ms", s.abs() * 1e3)),
            ),
        ];
        l.into_iter().filter(|f| !f.1.is_empty()).collect()
    }

    pub fn version(&self) -> Option<String> {
        self.get("mpv-version")
    }

    /// Everything that happened, without waiting.
    pub fn events(&self) -> Vec<Event> {
        let mut l = vec![];
        loop {
            let e = unsafe { &*(self.c.wait)(self.h, 0.) };
            match e.id {
                0 | 1 => return l,
                8 => l.push(Event::Loaded),
                21 => l.push(Event::Shown),
                5 if e.user >= FETCH && e.error < 0 => {
                    l.push(Event::NoSubtitles((e.user - FETCH) as usize))
                }
                7 if !e.data.is_null() => {
                    let end = unsafe { &*e.data.cast::<RawEnd>() };
                    match end.reason {
                        0 => l.push(Event::Ended),
                        4 => {
                            let s = unsafe { CStr::from_ptr((self.c.explain)(end.error)) };
                            l.push(Event::Failed(s.to_string_lossy().into_owned()));
                        }
                        _ => {}
                    }
                }
                22 if !e.data.is_null() => {
                    let p = unsafe { &*e.data.cast::<RawProperty>() };
                    if p.data.is_null() {
                        continue;
                    }
                    let n = match p.format {
                        DOUBLE => unsafe { *p.data.cast::<f64>() },
                        FLAG => unsafe { *p.data.cast::<c_int>() }.into(),
                        _ => continue,
                    };
                    if let Some(name) = WATCHED.get(e.user as usize - 1) {
                        l.push(Event::Number(name, n));
                    }
                }
                _ => {}
            }
        }
    }

    /// How wide the picture is for its height, on the screen.
    pub fn shape(&self) -> Option<f32> {
        let s: f32 = self.get("video-params/aspect")?.parse().ok()?;
        s.is_finite().then_some(s.clamp(0.5, 2.8))
    }

    pub fn pane(&self) -> isize {
        self.pane.id()
    }

    pub fn show(&self, on: bool) {
        self.pane.show(on);
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        self.pane.show(false);
        // Stopping can take a moment and needs our window to keep answering.
        let (h, destroy, pane) = (self.h as usize, self.c.destroy, self.pane.id());
        std::thread::spawn(move || {
            #[cfg(not(windows))]
            pane::disconnect(pane);
            unsafe { destroy(h as Handle) };
            pane::close(pane);
        });
    }
}

pub fn channels(n: u32) -> String {
    match n {
        1 => "mono".into(),
        2 => "stereo".into(),
        6 => "5.1".into(),
        8 => "7.1".into(),
        n => format!("{n} channels"),
    }
}

pub fn codec(name: &str) -> String {
    match name {
        "hevc" => "H.265".into(),
        "h264" => "H.264".into(),
        "eac3" => "Dolby Digital Plus".into(),
        "ac3" => "Dolby Digital".into(),
        "truehd" => "Dolby TrueHD".into(),
        "mpeg4" => "MPEG-4".into(),
        n => n.to_uppercase(),
    }
}

#[cfg(windows)]
pub mod pane {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::Rect;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// An empty child window for the video. It is switched off for input, so
    /// the mouse goes straight through to our own window.
    pub struct Pane(isize);

    /// The system's own number for one of our windows, 0 if it has none.
    pub fn of(window: &gpui_kit::Window) -> isize {
        match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        }
    }

    /// Moves the video into another of our windows.
    pub fn adopt(id: isize, window: isize) {
        if window != 0 {
            unsafe { SetParent(id as _, window as _) };
        }
    }

    impl Pane {
        pub fn new(window: &gpui_kit::Window) -> Option<Self> {
            let window = of(window);
            if window == 0 {
                return None;
            }
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let pane = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    std::ptr::null(),
                    WS_CHILD | WS_DISABLED | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                    0,
                    0,
                    16,
                    9,
                    window as _,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            (!pane.is_null()).then_some(Self(pane as isize))
        }

        pub fn id(&self) -> isize {
            self.0
        }

        pub fn show(&self, on: bool) {
            unsafe { ShowWindowAsync(self.0 as _, if on { SW_SHOWNA } else { SW_HIDE }) };
        }
    }

    pub fn arrange(id: isize, (x, y, w, h): Rect) {
        let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS;
        unsafe { SetWindowPos(id as _, std::ptr::null_mut(), x, y, w, h, flags) };
    }

    /// The mouse pointer, hidden while a film fills the screen.
    pub fn pointer(on: bool) {
        static HIDDEN: AtomicBool = AtomicBool::new(false);
        // Windows counts these calls, so only on a change.
        if HIDDEN.swap(!on, Ordering::Relaxed) == on {
            unsafe { ShowCursor(on.into()) };
        }
    }

    /// From any thread: the window's own thread takes it down.
    pub fn close(id: isize) {
        unsafe { PostMessageW(id as _, WM_CLOSE, 0, 0) };
    }
}

#[cfg(target_os = "macos")]
#[path = "mpv/mac.rs"]
pub mod pane;

#[cfg(target_os = "linux")]
#[path = "mpv/linux.rs"]
pub mod pane;
