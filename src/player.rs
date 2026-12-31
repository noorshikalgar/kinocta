//! The player: the picture fills the window, everything else floats over it.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{h_flex, v_flex, Disableable, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::api::{Error, Result};
use crate::console;
use crate::debug::{self, Check, Got};
use crate::desk;
use crate::details::{self, Facts};
use crate::lang;
use crate::library::{
    Beside, Chapter, Choice, Item, Kind, Library, Mark, Playable, Shape, Smaller, Strip, QUALITIES,
};
use crate::media;
use crate::motion::{Motion, QUICK};
use crate::mpv::{pane, Event, Mpv, Rect, Track};
use crate::pictures::{self, Pictures};
use crate::settings::{self, Escape};
use crate::theme::{self, size as ts};
use crate::ui;

mod corner;
mod small;

pub use corner::NARROW;
use small::Place;
pub use small::{Moved, BAR};

const TICK: Duration = Duration::from_millis(100);
/// The controls leave after this long without the mouse.
const REST: Duration = Duration::from_millis(2500);
/// With the mouse on the controls they stay longer, but not for ever: the
/// mouse may have gone to another screen.
const REST_ON_BAR: Duration = Duration::from_secs(8);
/// How tall the controls are.
const CONTROLS: f32 = 104.;
/// The picture appears out of the artwork.
const CURTAIN: Duration = Duration::from_millis(500);
const REPORT: Duration = Duration::from_secs(10);
/// The next episode is offered this long before the end, when the server
/// does not know where the credits start.
const NEARLY: f64 = 45.;
/// How wide the picture above the seek bar is.
const PEEK: f32 = 256.;
/// Sheets of small pictures kept. One is about 20 MB once it is unpacked.
const SHEETS: usize = 3;

#[derive(Clone, PartialEq)]
enum State {
    Opening,
    Playing,
    /// What, and what it means.
    Failed(SharedString, SharedString),
}

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Episodes,
    Audio,
    Subtitles,
    Quality,
    Pace,
    Info,
}

const SPEEDS: [f64; 6] = [0.75, 1., 1.25, 1.5, 1.75, 2.];
/// Where 1 is in `SPEEDS`.
const NORMAL: usize = 1;

/// A part of an episode that people skip.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Skip {
    Intro,
    Recap,
}

impl Skip {
    fn of(m: &Mark) -> Option<Self> {
        match m.kind.as_str() {
            "Intro" => Some(Skip::Intro),
            "Recap" => Some(Skip::Recap),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Skip::Intro => "intro",
            Skip::Recap => "recap",
        }
    }
}

/// The part to skip at this second, and where it ends.
fn part_at(marks: &[Mark], second: f64) -> Option<(Skip, f64)> {
    let here = |m: &&Mark| (m.start()..m.end() - 1.).contains(&second);
    let l = marks.iter().filter(here);
    l.filter_map(|m| Some((Skip::of(m)?, m.end()))).next()
}

/// The chapter this second is in.
fn chapter_at(l: &[Chapter], second: f64) -> Option<&Chapter> {
    l.iter().rev().find(|c| c.start() <= second)
}

/// Where the next chapter begins, or this one, or the one before when this one
/// has only just begun.
fn chapter_jump(l: &[Chapter], second: f64, on: bool) -> Option<f64> {
    let mut starts = l.iter().map(Chapter::start);
    match on {
        true => starts.find(|s| *s > second + 0.5),
        false => starts.rfind(|s| *s < second - 3.),
    }
}

/// When to stop for somebody who falls asleep.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sleep {
    Never,
    /// When this episode is over.
    Episode,
    /// Then, and how many minutes were chosen.
    At(Instant, u64),
}

impl Sleep {
    /// Whole minutes until then, never 0.
    fn minutes(self, now: Instant) -> Option<u64> {
        match self {
            Sleep::At(t, _) => Some(
                t.saturating_duration_since(now)
                    .as_secs()
                    .div_ceil(60)
                    .max(1),
            ),
            _ => None,
        }
    }
}

/// The player is done. What was seen, as (id, seconds, watched to the end).
/// And whether it filled the window.
pub struct Closed(pub Vec<(String, f64, bool)>, pub bool);

type Report = (&'static str, String, String, Option<String>, f64, bool);

/// How often the open details ask the server about its work.
const ASK_WORK: Duration = Duration::from_secs(3);

pub struct Player {
    library: Library,
    pictures: Entity<Pictures>,
    queue: Arc<Vec<Item>>,
    at: usize,
    start: f64,
    engine: Option<Mpv>,
    keys: Option<media::Keys>,
    /// The server has answered for this film, and how it failed.
    answer: Option<Option<Error>>,
    /// The debug console has that answer.
    told: bool,
    /// Parts of this file that were skipped by themselves. Once is enough:
    /// somebody who goes back wants to see it.
    skipped: Vec<Skip>,
    state: State,
    source: String,
    /// Parts of the film the server knows the times of.
    marks: Result<Vec<Mark>>,
    /// The part being shown that can be skipped, for its button.
    skippable: Option<Skip>,
    position: f64,
    length: f64,
    paused: bool,
    muted: bool,
    waiting: bool,
    tracks: Vec<Track>,
    panel: Option<Panel>,
    /// The panel being drawn: it is still there while it leaves.
    drawn: Panel,
    pop: Motion,
    bars: Motion,
    /// Artwork over the video until there is a picture. 1 is closed.
    curtain: Motion,
    next_card: Motion,
    /// The sign in the middle after play or pause, 1 to 0.
    pulse: Motion,
    on_bar: bool,
    /// Where the subtitles stand, in percent.
    line: i32,
    /// What was chosen for this show or film, as the server keeps it.
    choice: Choice,
    /// What this file should play: the choice, or what was on a moment ago.
    want: Choice,
    carry: Option<Choice>,
    /// Subtitles on their way, and those that did not come.
    fetching: Option<String>,
    lost: Option<String>,
    /// A place in `QUALITIES`.
    quality: usize,
    smaller: Option<Smaller>,
    /// A place in `SPEEDS`. For this sitting, not kept.
    speed: usize,
    sleep: Sleep,
    /// The timer has just stopped the film.
    slept: bool,
    minutes: Option<u64>,
    subtitle_size: i32,
    /// A choice the server has not heard of yet, and for what it is.
    unkept: Option<(String, Choice)>,
    keeping: Task<()>,
    facts: Facts,
    facts_at: Instant,
    /// What the server says about the file, and about the copy it makes.
    file: serde_json::Value,
    work: Option<serde_json::Value>,
    server: Option<String>,
    asking: Task<()>,
    asked_at: Option<Instant>,
    copied: bool,
    keep_credits: bool,
    seen: Vec<(String, f64, bool)>,
    reports: mpsc::Sender<Report>,
    reported: Instant,
    moved: (Instant, Point<Pixels>),
    seek: Entity<SliderState>,
    volume: Entity<SliderState>,
    dragged: Option<Instant>,
    /// The part of the film under the mouse on the seek bar.
    peek: Option<f32>,
    on_seek: bool,
    seek_place: Rc<Cell<Bounds<Pixels>>>,
    strip: Option<Strip>,
    chapters: Vec<Chapter>,
    /// Sheets of small pictures, the oldest first. `None` did not come.
    sheets: Vec<(u32, Option<image::RgbaImage>)>,
    /// The one small picture on screen, cut out of its sheet. Whole sheets
    /// are too big to draw.
    frame: Option<((u32, u32, u32), Arc<RenderImage>)>,
    asked: Option<(u32, Task<()>)>,
    /// Subtitle files beside the film, waiting for it to load.
    subtitles: Vec<Beside>,
    shown: bool,
    stage: Rc<Stage>,
    place: Place,
    /// The big window: the system's number for it, and ours.
    home: (isize, AnyWindowHandle),
    /// Of the picture, wide by high, once it is known.
    shape: Option<f32>,
    /// The second the small player shows.
    second: i64,
    list: UniformListScrollHandle,
    choices: ScrollHandle,
    focus: FocusHandle,
    opening: Task<()>,
    _tick: Task<()>,
    _watch: Vec<Subscription>,
}

/// "Intro 0:05 to 1:00", for the debug console.
fn mark_words(m: &Mark) -> String {
    let name = match m.kind.as_str() {
        "Intro" => "Intro",
        "Outro" => "Credits",
        "Recap" => "Recap",
        "Preview" => "Preview (Kinocta does not use it)",
        "Commercial" => "Commercial (Kinocta does not use it)",
        _ => "Unknown part (Kinocta does not use it)",
    };
    format!("{name} {} to {}", ui::clock(m.start()), ui::clock(m.end()))
}

/// Where the video is: under our whole window, or under the small player. It
/// never moves for controls.
#[derive(Default)]
struct Stage {
    pane: Cell<Option<isize>>,
    now: Cell<Option<Rect>>,
    /// The window the video belongs in.
    host: Cell<isize>,
}

impl Stage {
    /// Called while the page is drawn, with the size of the page.
    fn arrange(&self, room: Bounds<Pixels>, scale: f32) {
        let r = |p: Pixels| (f32::from(p) * scale).round() as i32;
        let next = (
            r(room.origin.x),
            r(room.origin.y),
            r(room.size.width).max(1),
            r(room.size.height).max(1),
        );
        if self.now.replace(Some(next)) != Some(next) {
            self.apply();
        }
    }

    fn apply(&self) {
        if let (Some(id), Some(all)) = (self.pane.get(), self.now.get()) {
            pane::arrange(id, all);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        debug::say("Player", "Closed");
        debug::set_playing(None);
        pane::pointer(true);
        desk::lights(self.home.0, true);
    }
}

impl EventEmitter<Closed> for Player {}

impl Focusable for Player {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Player {
    pub fn new(
        library: Library,
        pictures: Entity<Pictures>,
        queue: Arc<Vec<Item>>,
        at: usize,
        start: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let seek = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.0001));
        let volume = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(100.)
        });
        let mut watch = vec![
            cx.observe(&pictures, |_, _, cx| cx.notify()),
            cx.subscribe(&seek, |this, _, e: &SliderEvent, cx| {
                let (part, how) = match e {
                    SliderEvent::Change(v) => (v.start(), "absolute-percent+keyframes"),
                    SliderEvent::Release(v) => (v.start(), "absolute-percent+exact"),
                };
                this.dragged = Some(Instant::now());
                this.position = this.length * part as f64;
                let held = matches!(e, SliderEvent::Change(_)) || this.on_seek;
                this.peek_at(held.then_some(part), cx);
                this.run(&["seek", &format!("{:.4}", part * 100.), how]);
                cx.notify();
            }),
            cx.subscribe(&volume, |this, _, e: &SliderEvent, _| {
                if let SliderEvent::Change(v) = e {
                    this.set("volume", &format!("{:.0}", v.start()));
                    this.set("mute", "no");
                }
            }),
        ];
        if let Some(c) = console::shared(cx) {
            // It pushes the subtitles up.
            watch.push(cx.observe(&c, |_, _, cx| cx.notify()));
        }
        let tick = cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            if this.update_in(cx, |this, w, cx| this.tick(w, cx)).is_err() {
                return;
            }
        });
        // One thread, so the server hears things in the order they happened.
        let (reports, heard) = mpsc::channel::<Report>();
        let teller = library.clone();
        std::thread::spawn(move || {
            for (what, id, source, copy, at, paused) in heard {
                let _ = teller.report(what, &id, &source, copy.as_deref(), at, paused);
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self {
            engine: Mpv::new(window),
            keys: media::Keys::new(window),
            answer: None,
            told: false,
            library,
            pictures,
            queue,
            at,
            start,
            state: State::Opening,
            source: String::new(),
            marks: Ok(vec![]),
            skippable: None,
            position: start,
            length: 0.,
            skipped: vec![],
            paused: false,
            muted: false,
            waiting: false,
            tracks: vec![],
            panel: None,
            drawn: Panel::Audio,
            pop: Motion::at(0.),
            bars: Motion::at(1.),
            curtain: Motion::at(1.),
            next_card: Motion::at(0.),
            pulse: Motion::at(0.),
            on_bar: false,
            line: 100,
            choice: Choice::default(),
            want: Choice::default(),
            carry: None,
            fetching: None,
            lost: None,
            quality: settings::get(cx).quality,
            smaller: None,
            speed: NORMAL,
            sleep: Sleep::Never,
            slept: false,
            minutes: None,
            subtitle_size: settings::get(cx).subtitle_size,
            unkept: None,
            keeping: Task::ready(()),
            facts: vec![],
            facts_at: Instant::now(),
            file: serde_json::Value::Null,
            work: None,
            server: None,
            asking: Task::ready(()),
            asked_at: None,
            copied: false,
            keep_credits: false,
            seen: vec![],
            reports,
            reported: Instant::now(),
            moved: (Instant::now(), Point::default()),
            seek,
            volume,
            dragged: None,
            peek: None,
            on_seek: false,
            seek_place: Rc::default(),
            strip: None,
            chapters: vec![],
            sheets: vec![],
            frame: None,
            asked: None,
            subtitles: vec![],
            shown: false,
            stage: Rc::new(Stage {
                host: Cell::new(pane::of(window)),
                ..Default::default()
            }),
            place: Place::Full,
            home: (pane::of(window), window.window_handle()),
            shape: None,
            second: 0,
            list: UniformListScrollHandle::new(),
            choices: ScrollHandle::new(),
            focus,
            opening: Task::ready(()),
            _tick: tick,
            _watch: watch,
        };
        this.open(start, cx);
        this
    }

    fn item(&self) -> &Item {
        &self.queue[self.at]
    }

    fn next(&self) -> Option<&Item> {
        // Specials only follow specials.
        let special = self.item().season == Some(0);
        self.queue
            .get(self.at + 1)
            .filter(|n| special || n.season != Some(0))
    }

    fn previous(&self) -> Option<&Item> {
        let special = self.item().season == Some(0);
        self.queue
            .get(self.at.checked_sub(1)?)
            .filter(|n| special || n.season != Some(0))
    }

    /// The rest of the show arrived after the episode was started.
    pub fn set_queue(&mut self, queue: Arc<Vec<Item>>, cx: &mut Context<Self>) {
        if let Some(at) = queue.iter().position(|e| e.id == self.item().id) {
            (self.queue, self.at) = (queue, at);
            cx.notify();
        }
    }

    fn run(&self, words: &[&str]) {
        if let Some(e) = &self.engine {
            e.run(words);
        }
    }

    fn set(&self, name: &str, value: &str) {
        self.run(&["set", name, value]);
    }

    fn open(&mut self, start: f64, cx: &mut Context<Self>) {
        self.start = start;
        self.position = start;
        self.length = self.item().seconds();
        (self.answer, self.told) = (None, false);
        self.marks = Ok(vec![]);
        self.chapters.clear();
        self.skippable = None;
        debug::say("Player", format!("Opening {}", self.code()));
        self.tracks.clear();
        self.source.clear();
        self.forget_sheets(cx);
        self.keep_credits = false;
        self.skipped.clear();
        self.state = State::Opening;
        self.curtain.go(1., QUICK);
        self.wake();
        if self.engine.is_none() {
            self.state = State::Failed(
                "Video cannot be played on this computer yet".into(),
                match cfg!(target_os = "macos") {
                    true => "The video library is missing from the app. Download Kinocta again.",
                    false => "The video library (libmpv-2.dll) is missing. Put it beside the app and try again.",
                }
                .into(),
            );
            return;
        }
        let (library, id) = (self.library.clone(), self.item().id.clone());
        let (whole, quality, carry) = (self.whole(), self.quality, self.carry.clone());
        let unkept = self.unkept.take();
        let languages = settings::get(cx).languages;
        self.smaller = None;
        self.file = serde_json::Value::Null;
        (self.work, self.asked_at) = (None, None);
        (self.fetching, self.lost) = (None, None);
        self.opening = cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    if let Some((whole, choice)) = unkept {
                        let _ = library.set_choice(&whole, &choice);
                    }
                    let choice = library.choice(&whole);
                    let want = carry.unwrap_or_else(|| choice.clone());
                    (
                        library.playable(&id, quality, &want, &languages),
                        library.marks(&id),
                        (choice, want),
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                (this.choice, this.want) = r.2;
                this.carry = None;
                this.opened(r.0, r.1, cx)
            });
        });
        cx.notify();
    }

    fn opened(&mut self, p: Result<Playable>, marks: Result<Vec<Mark>>, cx: &mut Context<Self>) {
        self.marks = marks;
        let failed = p.as_ref().err().copied();
        match (p, &self.engine) {
            (Ok(p), Some(e)) => {
                self.want = p.want;
                if p.smaller.is_some() && self.want.subtitles.is_none() {
                    // From the file itself the engine finds these alone.
                    let first = p.subtitles.iter().find(|s| s.first);
                    self.want.subtitles = first.map(|s| s.key.clone());
                }
                // The languages of last time, before the first sound.
                let code = |c: &Option<String>| {
                    let c = c.as_deref().unwrap_or("");
                    c.split('|').next().unwrap_or("").to_owned()
                };
                let off = self.want.subtitles.as_deref() == Some("no");
                e.set("aid", "auto");
                e.set("sid", if off { "no" } else { "auto" });
                e.set("alang", &code(&self.want.audio));
                let slang = if off {
                    String::new()
                } else {
                    code(&self.want.subtitles)
                };
                e.set("slang", &slang);
                e.open(&p.url, &self.library.client.authorization(), self.start);
                self.source = p.source;
                self.strip = p.strip;
                self.chapters = p.chapters;
                self.smaller = p.smaller;
                self.file = p.file;
                self.subtitles = p.subtitles;
            }
            (Err(Error::NoSmaller), _) => {
                self.state = State::Failed(
                    "The server does not lower the quality".into(),
                    "It is probably switched off for your account. The owner of the server can allow it. The original quality still works.".into(),
                )
            }
            (Err(e), _) => {
                self.state = State::Failed(
                    "This does not open".into(),
                    match e {
                        Error::NoAnswer => "The server is not answering.".into(),
                        Error::Gone => "The server does not have it any more.".into(),
                        Error::Denied => "You are not allowed to watch it.".into(),
                        _ => "The server is in trouble.".into(),
                    },
                )
            }
            _ => {}
        }
        self.answer = Some(failed);
        self.write_down();
        cx.notify();
    }

    /// "S02E05", or that it is a film. Never the title.
    fn code(&self) -> String {
        match self.item().code() {
            c if c.is_empty() => "a film".into(),
            c => c,
        }
    }

    /// For the debug console: what the server has for this, and what not.
    /// Somebody can switch it on in the middle of the film, so it is asked
    /// again and again.
    fn write_down(&mut self) {
        if !debug::on() {
            self.told = false;
            return;
        }
        let Some(failed) = self.answer.filter(|_| !self.told) else {
            return;
        };
        self.told = true;
        let mut l = vec![];
        let mut add = |what: &'static str, got: Got, words: String| {
            let line = format!("{what}: {words}");
            match got {
                Got::Bad => debug::trouble("Player", line),
                _ => debug::say("Player", line),
            }
            l.push(Check { what, got, words })
        };
        if let Some(e) = failed {
            add("Video", Got::Bad, debug::why(e));
            return debug::set_playing(Some((self.code(), l)));
        }
        let video = match self.smaller {
            Some(_) => {
                let q = QUALITIES.get(self.quality).map_or("", |q| q.name);
                format!("{q} copy, made by the server")
            }
            None => "Original file".into(),
        };
        add("Video", Got::Yes, video);
        let (got, words) = match &self.marks {
            Ok(m) if m.is_empty() => (
                Got::No,
                "None. The server answered, but knows no times for this".into(),
            ),
            Ok(m) => {
                let used = m
                    .iter()
                    .any(|m| matches!(m.kind.as_str(), "Intro" | "Recap" | "Outro"));
                let words: Vec<_> = m.iter().map(mark_words).collect();
                (if used { Got::Yes } else { Got::No }, words.join(", "))
            }
            Err(Error::Gone) => (
                Got::No,
                "None. The server does not know this question, it came with Jellyfin 10.10".into(),
            ),
            Err(e) => (Got::Bad, debug::why(*e)),
        };
        add("Skip times", got, words);
        let (got, words) = match self.strip {
            Some(s) => (
                Got::Yes,
                format!("{} pictures, {} wide", s.thumbnail_count, s.width),
            ),
            None => (
                Got::No,
                "None. The server has not made them for this file".into(),
            ),
        };
        add("Seek pictures", got, words);
        // How many are inside the file, and how many beside it.
        let count = |kind: &str| {
            let all = self.file["MediaStreams"].as_array();
            let all = all.into_iter().flatten().filter(|s| s["Type"] == kind);
            let (beside, inside): (Vec<_>, Vec<_>) = all.partition(|s| s["IsExternal"] == true);
            (inside.len(), beside.len())
        };
        let got = |(a, b)| if a + b > 0 { Got::Yes } else { Got::No };
        for (what, n) in [("Sound", count("Audio")), ("Subtitles", count("Subtitle"))] {
            let words = match n {
                (0, 0) => "None".into(),
                (a, 0) => format!("{a} in the file"),
                (a, b) => format!("{a} in the file, {b} beside it"),
            };
            add(what, got(n), words);
        }
        if self.item().kind == Kind::Episode {
            match self.next() {
                Some(n) => add("Next episode", Got::Yes, n.code()),
                None => add("Next episode", Got::No, "None after this".into()),
            }
        }
        let start = match self.start > 0. {
            true => format!("From {}", ui::clock(self.start)),
            false => "From the beginning".into(),
        };
        add("Start", Got::Yes, start);
        debug::set_playing(Some((self.code(), l)));
    }

    /// What a choice of sound and subtitles is for: the show, or the film.
    fn whole(&self) -> String {
        let i = self.item();
        i.series_id.clone().unwrap_or_else(|| i.id.clone())
    }

    fn report(&mut self, what: &'static str) {
        if self.source.is_empty() {
            return;
        }
        self.reported = Instant::now();
        let r = (
            what,
            self.item().id.clone(),
            self.source.clone(),
            self.smaller.as_ref().map(|s| s.session.clone()),
            self.position,
            self.paused,
        );
        let _ = self.reports.send(r);
    }

    /// This one is over, or left.
    fn leave(&mut self, to_the_end: bool) {
        if self.state == State::Playing {
            self.report("/Stopped");
            // The server counts 90 % as watched.
            let done = to_the_end || self.position > self.length * 0.9;
            let id = self.item().id.clone();
            self.seen.retain(|s| s.0 != id);
            self.seen
                .push((id, if done { 0. } else { self.position }, done));
        }
        self.source.clear();
    }

    fn go(&mut self, at: usize, cx: &mut Context<Self>) {
        self.leave(false);
        self.at = at;
        // Watched before: from the start. Half seen: go on.
        let start = self.item().position();
        self.open(start, cx);
    }

    fn play_previous(&mut self, cx: &mut Context<Self>) {
        if self.previous().is_some() {
            self.leave(false);
            self.at -= 1;
            self.open(0., cx);
        }
    }

    /// The keyboard's own keys, and what the system shows about the film.
    fn media(&mut self, cx: &mut Context<Self>) {
        let pressed = self.keys.as_ref().map_or(vec![], media::Keys::pressed);
        for key in pressed {
            match key {
                media::Key::Play => self.set("pause", "no"),
                media::Key::Pause => self.set("pause", "yes"),
                media::Key::Toggle => self.toggle_pause(),
                media::Key::Next => self.play_next(cx),
                media::Key::Previous => self.play_previous(cx),
            }
            self.wake();
        }
        let i = self.item();
        let code = i.code();
        let now = media::Now {
            title: i.title().to_owned(),
            more: match code.is_empty() {
                true => String::new(),
                false => format!("{code}  {}", i.name),
            },
            paused: self.paused,
            next: self.next().is_some(),
            previous: self.previous().is_some(),
        };
        if let Some(k) = &mut self.keys {
            k.tell(now);
        }
    }

    fn play_next(&mut self, cx: &mut Context<Self>) {
        if self.next().is_some() {
            self.leave(false);
            self.at += 1;
            self.open(0., cx);
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(false);
        self.keep_now(cx);
        let full = self.full();
        self.leave_corner(cx);
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.stage.pane.set(None);
        self.engine = None;
        self.forget_sheets(cx);
        pane::pointer(true);
        desk::lights(self.home.0, true);
        cx.emit(Closed(std::mem::take(&mut self.seen), full));
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.media(cx);
        self.write_down();
        let settings = settings::get(cx);
        let events = self.engine.as_ref().map_or(vec![], Mpv::events);
        // With nothing on the picture there is nothing to draw again.
        let quiet = |e: &Event| matches!(e, Event::Number("time-pos", _));
        let mut changed = events.iter().any(|e| !quiet(e))
            || (!events.is_empty() && (self.bars.to() > 0. || self.next_card.to() > 0.));
        for e in events {
            match e {
                Event::Loaded => {
                    self.state = State::Playing;
                    debug::say("Player", "The video is open");
                    self.report("");
                    let size = self.subtitle_size as f32 / 100.;
                    self.set("sub-scale", &format!("{size:.2}"));
                    self.set_delay();
                    if self.smaller.is_none() {
                        for s in &self.subtitles {
                            self.run(&["sub-add", &s.url, "auto", &s.name, &s.lang]);
                        }
                    }
                    self.tracks = self.read_tracks();
                    self.choose_again();
                    self.wake();
                }
                Event::NoSubtitles(n) => {
                    let key = self.subtitles.get(n).map(|s| s.key.clone());
                    // Somebody may have chosen others meanwhile.
                    if key.is_some() && key == self.fetching {
                        debug::trouble("Player", "The subtitles did not come");
                        self.lost = self.fetching.take();
                        self.want.subtitles = Some("no".into());
                        self.tracks = self.read_tracks();
                    }
                }
                Event::Shown => {
                    // It comes again after every jump.
                    if self.curtain.to() > 0. {
                        debug::say("Player", "The first picture is on screen");
                    }
                    self.curtain.go(0., CURTAIN)
                }
                Event::Ended => {
                    self.leave(true);
                    let sleep = self.sleep == Sleep::Episode;
                    if settings.play_next && !sleep && self.next().is_some() {
                        self.at += 1;
                        self.open(0., cx);
                    } else {
                        return self.close(window, cx);
                    }
                }
                Event::Failed(why) => {
                    debug::trouble("Player", format!("The file does not play: {why}"));
                    self.source.clear();
                    self.state = State::Failed(
                        "This file does not play".into(),
                        format!("The player says: {why}.").into(),
                    );
                }
                Event::Number(name, n) if self.state == State::Playing => match name {
                    "time-pos" if self.dragged.is_none() => self.position = n,
                    "duration" => self.length = n,
                    "pause" => {
                        if self.paused != (n != 0.) {
                            self.pulse = Motion::at(1.);
                            self.pulse.go(0., Duration::from_millis(700));
                        }
                        self.paused = n != 0.;
                        self.slept &= self.paused;
                        self.report("/Progress");
                    }
                    "mute" => self.muted = n != 0.,
                    "paused-for-cache" => {
                        if n != 0. && !self.waiting {
                            debug::trouble("Player", "Waiting for more of the video");
                        }
                        self.waiting = n != 0.
                    }
                    "track-list/count" => {
                        self.tracks = self.read_tracks();
                        self.choose_again();
                    }
                    _ => {}
                },
                Event::Number(..) => {}
            }
        }
        if self
            .dragged
            .is_some_and(|t| t.elapsed() > Duration::from_millis(400))
        {
            self.dragged = None;
        }
        let playing = self.state == State::Playing && self.dragged.is_none();
        if let Some((part, _)) = self.part().filter(|_| playing) {
            let wanted = match part {
                Skip::Intro => settings.skip_intros,
                Skip::Recap => settings.skip_recaps,
            };
            if wanted && !self.skipped.contains(&part) {
                self.skipped.push(part);
                let name = part.name();
                debug::say(
                    "Player",
                    format!("Skipping the {name}, as chosen in Settings"),
                );
                self.skip_part();
            }
        }
        let asleep = matches!(self.sleep, Sleep::At(t, _) if t <= Instant::now());
        if asleep && self.state == State::Playing {
            debug::say("Player", "The sleep timer stopped the video");
            self.sleep = Sleep::Never;
            self.set("pause", "yes");
            self.slept = true;
            changed = true;
        }
        let minutes = self.sleep.minutes(Instant::now());
        changed |= minutes != self.minutes;
        self.minutes = minutes;
        // The button comes and goes with the time alone, also when the
        // controls are away and nothing else is drawn again.
        let part = self.part().map(|p| p.0);
        if part != self.skippable {
            if let Some(old) = self.skippable {
                debug::say("Player", format!("The {} is over", old.name()));
            }
            if let Some(new) = part {
                let name = new.name();
                debug::say(
                    "Player",
                    format!("The {name} begins: the skip button is shown"),
                );
            }
            self.skippable = part;
            changed = true;
        }
        if self.state == State::Playing && self.reported.elapsed() > REPORT {
            self.report("/Progress");
        }
        if self.dragged.is_none() && self.length > 0. {
            let part = (self.position / self.length).clamp(0., 1.) as f32;
            if (self.seek.read(cx).value().start() - part).abs() > 0.0002 {
                self.seek.update(cx, |s, cx| s.set_value(part, window, cx));
            }
        }
        let mouse = window.mouse_position();
        if mouse != self.moved.1 {
            self.moved = (Instant::now(), mouse);
        }
        if self.panel == Some(Panel::Info) && self.facts_at.elapsed() > Duration::from_secs(1) {
            self.read_facts(cx);
            changed = true;
        }
        if !self.full() {
            // The time left goes down in the small player.
            let second = self.position as i64;
            if second != self.second && self.state == State::Playing {
                let shape = self.engine.as_ref().and_then(Mpv::shape);
                self.shape = shape.or(self.shape);
            }
            changed |= second != self.second;
            self.second = second;
            self.uncover();
            if changed {
                cx.notify();
            }
            return;
        }
        let bars = if self.resting() { 0. } else { 1. };
        let card = if self.next().is_some() && self.sleep != Sleep::Episode && self.at_the_end() {
            1.
        } else {
            0.
        };
        changed |= bars != self.bars.to() || card != self.next_card.to();
        self.bars.go(bars, QUICK);
        self.next_card.go(card, QUICK);
        pane::pointer(bars > 0.);
        desk::lights(self.home.0, bars > 0.);
        self.uncover();
        if changed {
            cx.notify();
        }
    }

    fn forget_sheets(&mut self, cx: &mut Context<Self>) {
        (self.peek, self.strip, self.asked) = (None, None, None);
        self.sheets.clear();
        if let Some((_, p)) = self.frame.take() {
            cx.drop_image(p, None);
        }
    }

    /// Cuts out the picture for the place under the mouse, if it is here.
    fn cut_frame(&mut self, cx: &mut Context<Self>) {
        let (Some(part), Some(s)) = (self.peek, self.strip) else {
            return;
        };
        let at = s.at(part as f64 * self.length);
        if self.frame.as_ref().is_some_and(|f| f.0 == at) {
            return;
        }
        let sheet = self.sheets.iter().find(|x| x.0 == at.0);
        let Some(sheet) = sheet.and_then(|x| x.1.as_ref()) else {
            return;
        };
        let (x, y) = (at.1 * s.width, at.2 * s.height);
        if x + s.width > sheet.width() || y + s.height > sheet.height() {
            return;
        }
        let cut = image::imageops::crop_imm(sheet, x, y, s.width, s.height).to_image();
        if let Some((_, old)) = self.frame.replace((at, pictures::ready(cut))) {
            cx.drop_image(old, None);
        }
    }

    /// The mouse is over this part of the film on the seek bar, or it left.
    fn peek_at(&mut self, part: Option<f32>, cx: &mut Context<Self>) {
        if self.peek != part {
            self.peek = part;
            self.ask_sheet(cx);
            self.cut_frame(cx);
            cx.notify();
        }
    }

    /// Fetches the sheet under the mouse. One at a time: a fast mouse passes
    /// many, and only the last one matters.
    fn ask_sheet(&mut self, cx: &mut Context<Self>) {
        let (Some(part), Some(strip), None) = (self.peek, self.strip, &self.asked) else {
            return;
        };
        let (n, ..) = strip.at(part as f64 * self.length);
        if let Some(i) = self.sheets.iter().position(|s| s.0 == n) {
            let used = self.sheets.remove(i);
            return self.sheets.push(used);
        }
        let (library, id, source) = (
            self.library.clone(),
            self.item().id.clone(),
            self.source.clone(),
        );
        let task = cx.spawn(async move |this, cx| {
            let sheet = cx
                .background_executor()
                .spawn(async move {
                    let b = library.sheet(&id, &source, strip.width, n).ok()?;
                    pictures::unpack(&b)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.sheets.push((n, sheet));
                if this.sheets.len() > SHEETS {
                    this.sheets.remove(0);
                }
                this.asked = None;
                this.ask_sheet(cx);
                this.cut_frame(cx);
                cx.notify();
            });
        });
        self.asked = Some((n, task));
    }

    fn wake(&mut self) {
        self.moved.0 = Instant::now();
        self.bars.go(1., QUICK);
    }

    fn read_facts(&mut self, cx: &mut Context<Self>) {
        self.facts = match self.state {
            State::Playing => self.engine.as_ref().map_or(vec![], Mpv::facts),
            _ => vec![],
        };
        self.facts_at = Instant::now();
        let copy = self.smaller.is_some();
        let old = self.asked_at.is_none_or(|t| t.elapsed() > ASK_WORK);
        if !old || !(copy || self.server.is_none()) {
            return;
        }
        self.asked_at = Some(Instant::now());
        let (library, known) = (self.library.clone(), self.server.clone());
        self.asking = cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let work = if copy { library.work() } else { None };
                    (work, known.or_else(|| library.server_version()))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.server = r.1;
                // Finished or not heard: the last words stay.
                if r.0.is_some() && this.smaller.is_some() {
                    this.work = r.0;
                }
                cx.notify();
            });
        });
    }

    /// Everything the details panel shows, in parts.
    fn details(&self) -> Vec<(&'static str, Facts)> {
        let mut l = vec![("Now playing", self.facts.clone())];
        if let Some(s) = &self.smaller {
            let chosen = QUALITIES.get(self.quality).map_or("", |q| q.name);
            let mut work = vec![("Chosen", chosen.to_owned())];
            work.extend(
                self.work
                    .as_ref()
                    .map_or(vec![], |w| details::work(w, &self.file)),
            );
            work.push(("Session", s.session.clone()));
            l.push(("Transcoding on the server", work));
        }
        l.push(("Original file", details::original(&self.file)));
        let mut app = vec![("Kinocta", crate::VERSION.to_owned())];
        app.extend(self.server.clone().map(|v| ("Jellyfin", v)));
        let engine = self.engine.as_ref().and_then(Mpv::version);
        app.extend(engine.map(|v| ("Engine", v)));
        l.push(("Versions", app));
        l.retain(|p| !p.1.is_empty());
        l
    }

    fn read_tracks(&self) -> Vec<Track> {
        let mut l = self.engine.as_ref().map_or(vec![], Mpv::tracks);
        // They arrive in any order. Show them in the order of the file.
        let place = |t: &Track| {
            let url = t.beside.as_ref()?;
            self.subtitles.iter().position(|s| s.url == *url)
        };
        l.sort_by_key(|t| (t.audio, place(t)));
        for t in l.iter_mut() {
            if let Some(n) = place(t) {
                t.key = self.subtitles[n].key.clone();
            }
        }
        if let Some(s) = &self.smaller {
            // Beside a copy only the subtitles somebody wants are fetched: a
            // film can have dozens, and the connection is slow.
            let none = !l.iter().any(|t| !t.audio && t.on);
            for (n, s) in self.subtitles.iter().enumerate() {
                if !l.iter().any(|t| t.beside.as_ref() == Some(&s.url)) {
                    l.push(Track {
                        audio: false,
                        id: waiting(n),
                        name: s.name.clone(),
                        key: s.key.clone(),
                        on: none && self.fetching.as_ref() == Some(&s.key),
                        forced: s.forced,
                        beside: Some(s.url.clone()),
                    });
                }
            }
            l.sort_by_key(|t| (t.audio, place(t)));
            // The copy has one sound track. The file has these.
            l.retain(|t| !t.audio);
            l.extend(s.sounds.iter().map(|(n, name, key)| Track {
                audio: true,
                id: *n,
                name: name.clone(),
                key: key.clone(),
                on: s.sound == Some(*n),
                forced: false,
                beside: None,
            }));
        }
        l
    }

    /// Another picture quality, from the same place in the film.
    fn choose_quality(&mut self, n: usize, cx: &mut Context<Self>) {
        if self.quality == n && !matches!(self.state, State::Failed(..)) {
            return;
        }
        self.quality = n;
        settings::change(cx, |s| s.quality = n);
        self.reopen(cx);
    }

    fn reopen(&mut self, cx: &mut Context<Self>) {
        if self.state == State::Playing {
            self.report("/Stopped");
        }
        // The same sound and subtitles as now, chosen or not.
        self.tracks = self.read_tracks();
        let on = |audio| self.tracks.iter().find(|t| t.audio == audio && t.on);
        match self.state {
            State::Playing => {
                self.carry = Some(Choice {
                    delay: self.choice.delay,
                    audio: on(true).map(|t| t.key.clone()),
                    subtitles: Some(on(false).map_or("no".into(), |t| t.key.clone())),
                })
            }
            State::Failed(..) => self.carry = Some(self.want.clone()),
            // Not there yet: whatever was on its way stays on its way.
            State::Opening => {}
        }
        self.panel = None;
        self.pop.go(0., QUICK);
        self.open(self.position, cx);
    }

    fn resting(&self) -> bool {
        let long = if self.on_bar { REST_ON_BAR } else { REST };
        !self.paused
            && self.panel.is_none()
            && self.state == State::Playing
            && self.moved.0.elapsed() > long
    }

    /// Subtitles stand above the controls and the debug console while those
    /// are there.
    fn lift_subtitles(&mut self, tall: f32, console: f32) {
        let mut up = CONTROLS * self.bars.now();
        if console > 0. {
            up = up.max(self.above() + console);
        }
        let line = (100. - 100. * up / tall.max(1.)).round() as i32;
        if line != self.line {
            self.line = line;
            self.set("sub-pos", &line.to_string());
        }
    }

    /// Shows the video once there is a picture.
    fn uncover(&mut self) {
        let Some(e) = &self.engine else { return };
        if self.stage.pane.get() != Some(e.pane()) {
            self.stage.pane.set(Some(e.pane()));
            pane::adopt(e.pane(), self.stage.host.get());
            self.stage.apply();
            self.shown = false;
        }
        let on = self.state == State::Playing;
        if on != self.shown {
            e.show(on);
            self.shown = on;
        }
    }

    fn full_screen(&mut self, window: &mut Window) {
        window.toggle_fullscreen();
        self.wake();
    }

    fn set_speed(&mut self, n: usize, cx: &mut Context<Self>) {
        self.speed = n.min(SPEEDS.len() - 1);
        self.set("speed", &SPEEDS[self.speed].to_string());
        cx.notify();
    }

    /// What is not as usual, in the middle of the controls.
    fn status(&self) -> String {
        if self.waiting {
            return "Loading more of the film".into();
        }
        let mut l = vec![];
        if self.speed != NORMAL {
            l.push(format!("{}× speed", SPEEDS[self.speed]));
        }
        match self.sleep {
            _ if self.slept => l.push("Stopped by the sleep timer".into()),
            Sleep::Never => {}
            Sleep::Episode => l.push("Stops after this episode".into()),
            Sleep::At(..) => l.extend(self.minutes.map(|m| format!("Stops in {m} min"))),
        }
        let chapter = chapter_at(&self.chapters, self.position);
        l.extend(chapter.map(|c| c.name.clone()).filter(|n| !n.is_empty()));
        l.join("  ·  ")
    }

    fn jump(&mut self, on: bool) {
        if self.state != State::Playing {
            return;
        }
        let to = chapter_jump(&self.chapters, self.position, on);
        if let Some(to) = to.or((!on && !self.chapters.is_empty()).then_some(0.)) {
            self.run(&["seek", &format!("{to:.3}"), "absolute+exact"]);
        }
    }

    /// Small signs on the seek bar where chapters begin. They stand out above
    /// and below it: a gap alone gets lost on a dark film.
    fn chapter_marks(&self) -> Vec<Div> {
        let wide = f32::from(self.seek_place.get().size.width);
        if self.length <= 0. || wide <= 0. {
            return vec![];
        }
        let x = |s: f64| (s / self.length) as f32 * wide;
        let knob = x(self.position);
        self.chapters
            .iter()
            .map(|c| x(c.start()))
            // None at the ends, and none across the knob.
            .filter(|at| *at > 4. && *at < wide - 4. && (at - knob).abs() > 11.)
            .map(|at| {
                div()
                    .absolute()
                    .left(px(at - 2.))
                    .top(px(5.))
                    .w(px(4.))
                    .h(px(14.))
                    .px(px(1.))
                    .bg(rgb(0x0b0c0e))
                    .child(div().size_full().bg(theme::text()))
            })
            .collect()
    }

    fn toggle_pause(&mut self) {
        self.run(&["cycle", "pause"]);
    }

    fn skip(&mut self, seconds: f64) {
        self.run(&["seek", &format!("{seconds}"), "relative+exact"]);
    }

    fn show(&mut self, panel: Panel, cx: &mut Context<Self>) {
        if self.panel == Some(panel) {
            return self.shut(cx);
        }
        if self.panel.is_some() {
            // From one panel to another: no way down and up again.
            self.pop = Motion::at(0.5);
        }
        (self.panel, self.drawn) = (Some(panel), panel);
        self.pop.go(1., QUICK);
        self.wake();
        match panel {
            Panel::Episodes => self.list.scroll_to_item(self.at, ScrollStrategy::Center),
            Panel::Audio | Panel::Subtitles => self.tracks = self.read_tracks(),
            Panel::Quality | Panel::Pace => {}
            Panel::Info => {
                self.copied = false;
                self.read_facts(cx)
            }
        }
        cx.notify();
    }

    fn shut(&mut self, cx: &mut Context<Self>) {
        self.panel = None;
        self.pop.go(0., QUICK);
        self.wake();
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = &e.keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return;
        }
        match e.keystroke.key.as_str() {
            "space" | "k" => self.toggle_pause(),
            "left" => self.skip(-10.),
            "right" => self.skip(30.),
            "up" => self.run(&["add", "volume", "5"]),
            "down" => self.run(&["add", "volume", "-5"]),
            "m" => self.run(&["cycle", "mute"]),
            "f" => self.full_screen(window),
            "n" => self.play_next(cx),
            "p" => self.play_previous(cx),
            "e" if self.queue.len() > 1 => self.show(Panel::Episodes, cx),
            "a" => self.show(Panel::Audio, cx),
            "c" => self.show(Panel::Subtitles, cx),
            "i" => self.show(Panel::Info, cx),
            "q" => self.show(Panel::Quality, cx),
            "t" => self.show(Panel::Pace, cx),
            "w" => return self.shrink(Escape::Corner, window, cx),
            "pageup" => self.jump(false),
            "pagedown" => self.jump(true),
            "[" => self.set_speed(self.speed.saturating_sub(1), cx),
            "]" => self.set_speed(self.speed + 1, cx),
            "s" => self.skip_part(),
            "escape" => {
                if self.panel.is_some() {
                    self.shut(cx);
                } else if console::shut(cx) {
                } else if window.is_fullscreen() {
                    self.full_screen(window);
                } else {
                    return self.step_back(window, cx);
                }
            }
            _ => return,
        }
        self.wake();
        cx.stop_propagation();
        cx.notify();
    }

    fn marks_of(&self, kind: &'static str) -> impl Iterator<Item = &Mark> {
        let all = self.marks.as_deref().unwrap_or(&[]);
        all.iter().filter(move |m| m.kind == kind)
    }

    fn part(&self) -> Option<(Skip, f64)> {
        let marks = self.marks.as_ref().ok()?;
        part_at(marks, self.position).filter(|_| self.state == State::Playing)
    }

    fn skip_part(&mut self) {
        if let Some((_, end)) = self.part() {
            self.run(&["seek", &format!("{end:.3}"), "absolute+exact"]);
        }
    }

    fn at_the_end(&self) -> bool {
        if self.state != State::Playing || self.length < 120. || self.keep_credits {
            return false;
        }
        let credits = self.marks_of("Outro").next().map(Mark::start);
        self.position >= credits.unwrap_or(self.length - NEARLY)
    }

    /// As if the server had said no: tests have no video engine to ask with.
    #[cfg(test)]
    pub fn refused(&mut self, cx: &mut Context<Self>) {
        self.opened(Err(Error::Gone), Ok(vec![]), cx);
    }

    #[cfg(test)]
    pub fn is_told(&self) -> bool {
        self.told
    }

    /// The page in words, for the journey tests.
    #[cfg(test)]
    pub fn describe(&self) -> String {
        let i = self.item();
        let next = self.next().map(|n| n.code()).unwrap_or_default();
        let state = match &self.state {
            State::Opening => "opening",
            State::Playing => "playing",
            State::Failed(w, _) => w,
        };
        format!(
            "player {} {} from {}, next {next}: {state}",
            i.title(),
            i.code(),
            self.start
        )
    }

    fn head(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let i = self.item();
        let more = match i.code() {
            c if c.is_empty() => String::new(),
            c => format!("{c}  {}", i.name),
        };
        let b = self.bars.now();
        v_flex()
            .absolute()
            .top(px(-12. * (1. - b)))
            .left_0()
            .right_0()
            .pb(px(40.))
            .opacity(b)
            .bg(shade(180., 0xd9))
            .when(!window.is_fullscreen(), |d| {
                // Without this a click on the bar, or on its buttons, would
                // also be a click on the film under it.
                d.child(
                    div()
                        .occlude()
                        .child(TitleBar::new().child(crate::APP_NAME)),
                )
            })
            .child(
                h_flex()
                    .id("head")
                    .occlude()
                    .on_hover(cx.listener(|this, on: &bool, _, _| this.on_bar = *on))
                    .h(px(56.))
                    .px_4()
                    .gap_3()
                    .child(
                        ui::round("back", "arrow-left", "Back to the library (Esc)", cx)
                            .on_click(cx.listener(|this, _, w, cx| this.step_back(w, cx))),
                    )
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(i.title().to_owned()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme::text_2())
                            .child(more),
                    ),
            )
    }

    /// The whole window: takes clicks, and tells the video its size.
    fn stage(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let stage = self.stage.clone();
        div()
            .id("stage")
            .absolute()
            .size_full()
            .child(
                canvas(
                    move |b, w, _| stage.arrange(b, desk::scale(w)),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .on_click(cx.listener(|this, e: &ClickEvent, w, cx| {
                if this.panel.is_some() {
                    return this.shut(cx);
                }
                if this.state != State::Playing {
                    return;
                }
                this.toggle_pause();
                // The first click of a double click paused it, this undid it.
                if e.click_count() == 2 {
                    this.full_screen(w);
                }
                cx.notify();
            }))
    }

    /// The artwork while a film opens, or what went wrong.
    fn curtain(&self, cx: &mut Context<Self>) -> Option<Div> {
        let c = self.curtain.now();
        if c <= 0. && !matches!(self.state, State::Failed(..)) {
            return None;
        }
        let art = self.item().picture(Shape::Backdrop);
        let words = match &self.state {
            State::Failed(what, why) => v_flex()
                .occlude()
                .items_center()
                .gap_3()
                .max_w(px(460.))
                .child(
                    div()
                        .text_size(px(ts::SECTION))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(what.clone()),
                )
                .child(
                    div()
                        .text_color(theme::text_2())
                        .text_center()
                        .child(why.clone()),
                )
                .child(
                    h_flex()
                        .mt_3()
                        .gap_2()
                        .children(match self.quality {
                            // The way out when the server cannot do it.
                            1.. => Some(
                                ui::primary("original", cx)
                                    .label("Play the original")
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.choose_quality(0, cx)),
                                    ),
                            ),
                            0 => None,
                        })
                        .child(
                            match self.quality {
                                1.. => ui::quiet("again", cx),
                                0 => ui::primary("again", cx),
                            }
                            .label("Try again")
                            .on_click(cx.listener(|this, _, w, cx| {
                                if this.engine.is_none() {
                                    this.engine = Mpv::new(w);
                                }
                                let at = this.position;
                                this.open(at, cx);
                            })),
                        )
                        .child(
                            ui::quiet("leave", cx)
                                .label("Back")
                                .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
                        ),
                ),
            _ => v_flex()
                .items_center()
                .gap_3()
                .child(ui::title(self.item().title().to_owned()))
                .child(
                    div()
                        .text_color(theme::text_2())
                        .child(format!("Opening {}", self.item().name)),
                ),
        };
        let solid = matches!(self.state, State::Failed(..));
        Some(
            div()
                .absolute()
                .size_full()
                .opacity(if solid { 1. } else { c })
                .bg(rgb(0x000000))
                .when(art.is_some(), |d| {
                    d.child(
                        ui::art(&self.pictures, art, cx)
                            .absolute()
                            .size_full()
                            .opacity(0.35),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(words),
                ),
        )
    }

    /// Play or pause, shown for a moment in the middle.
    fn pulse(&self) -> Option<Div> {
        let p = self.pulse.now();
        (p > 0. && self.state == State::Playing).then(|| {
            div()
                .absolute()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .opacity(p)
                .child(
                    div()
                        .size(px(88. + 24. * (1. - p)))
                        .rounded_full()
                        .bg(rgba(0x000000a6))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui::icon(if self.paused { "pause" } else { "play" }).size(px(36.))),
                )
        })
    }

    /// Offers the next episode, floating above the controls.
    fn next_card(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let v = self.next_card.now();
        let n = self.next().filter(|_| v > 0.)?.clone();
        let when = match settings::get(cx).play_next {
            true => format!("Next episode in {}", ui::clock(self.length - self.position)),
            false => "Next episode".into(),
        };
        let still = ui::art(&self.pictures, n.picture(Shape::Still), cx);
        Some(
            floating("next-card", v)
                .w(px(400.))
                .p_4()
                .gap_4()
                .bottom(px(self.above() - 12. * (1. - v)))
                .child(
                    h_flex()
                        .gap_4()
                        .child(still.w(px(128.)).h(px(72.)).rounded(px(8.)).flex_shrink_0())
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_color(theme::text_2()).child(when))
                                .child(
                                    div()
                                        .text_size(px(16.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .truncate()
                                        .child(n.name.clone()),
                                )
                                .child(div().text_color(theme::text_2()).child(n.code())),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            ui::primary("play-next", cx)
                                .icon(ui::icon("play"))
                                .label("Play now")
                                .on_click(cx.listener(|this, _, _, cx| this.play_next(cx))),
                        )
                        .child(ui::quiet("credits", cx).label("Watch credits").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.keep_credits = true;
                                cx.notify();
                            }),
                        )),
                ),
        )
    }

    /// Floating things stand on the controls, or go down when those leave.
    fn above(&self) -> f32 {
        24. + (CONTROLS - 8.) * self.bars.now()
    }

    fn controls(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let playing = self.state == State::Playing;
        let full = window.is_fullscreen();
        let b = self.bars.now();
        let time = |s: String| {
            div()
                .w(px(64.))
                .flex_shrink_0()
                .text_center()
                .text_size(px(ts::SMALL))
                .child(s)
        };
        let door = |panel: Panel, icon: &str, tip: &str, cx: &mut Context<Self>| {
            ui::round(SharedString::from(format!("{icon}-door")), icon, tip, cx)
                .when(self.panel == Some(panel), |b| b.bg(theme::glass_hover()))
                .on_click(cx.listener(move |this, _, _, cx| this.show(panel, cx)))
        };
        let (pp, pp_tip) = match self.paused {
            true => ("play", "Play (Space)"),
            false => ("pause", "Pause (Space)"),
        };
        let (sound, sound_tip) = match self.muted {
            true => ("volume-x", "Sound on (M)"),
            false => ("volume-2", "Sound off (M)"),
        };
        let row = h_flex()
            .gap_1()
            .child(
                ui::round("pp", pp, pp_tip, cx)
                    .size(px(48.))
                    .disabled(!playing)
                    .on_click(cx.listener(|this, _, _, _| this.toggle_pause())),
            )
            .child(
                ui::round("less", "rotate-ccw", "10 seconds back (Left)", cx)
                    .disabled(!playing)
                    .on_click(cx.listener(|this, _, _, _| this.skip(-10.))),
            )
            .child(
                ui::round("more", "rotate-cw", "30 seconds on (Right)", cx)
                    .disabled(!playing)
                    .on_click(cx.listener(|this, _, _, _| this.skip(30.))),
            )
            .when(self.previous().is_some(), |d| {
                d.child(
                    ui::round("previous", "skip-back", "Previous episode (P)", cx)
                        .on_click(cx.listener(|this, _, _, cx| this.play_previous(cx))),
                )
            })
            .when(self.next().is_some(), |d| {
                d.child(
                    ui::round("next", "skip-forward", "Next episode (N)", cx)
                        .on_click(cx.listener(|this, _, _, cx| this.play_next(cx))),
                )
            })
            .child(
                ui::round("mute", sound, sound_tip, cx)
                    .on_click(cx.listener(|this, _, _, _| this.run(&["cycle", "mute"]))),
            )
            .child(
                div()
                    .w(px(96.))
                    .child(Slider::new(&self.volume).accessibility_label("Volume")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_3()
                    .truncate()
                    .text_color(theme::text_2())
                    .child(self.status()),
            )
            .when(self.queue.len() > 1, |d| {
                d.child(door(Panel::Episodes, "list-video", "Episodes (E)", cx))
            })
            .child(door(Panel::Audio, "audio-lines", "Audio (A)", cx))
            .child(door(Panel::Subtitles, "captions", "Subtitles (C)", cx))
            .child(door(Panel::Quality, "gauge", "Quality (Q)", cx))
            .child(door(Panel::Pace, "timer", "Speed and sleep timer (T)", cx))
            .child(door(Panel::Info, "info", "About this file (I)", cx))
            .when(window.viewport_size().width > px(900.), |d| {
                d.child(
                    ui::round("small", "picture-in-picture-2", "Small window (W)", cx)
                        .on_click(cx.listener(|this, _, w, cx| this.shrink(Escape::Corner, w, cx))),
                )
            })
            .child(
                ui::round(
                    "full",
                    if full { "minimize" } else { "maximize" },
                    if full {
                        "Leave full screen (F)"
                    } else {
                        "Full screen (F)"
                    },
                    cx,
                )
                .on_click(cx.listener(|this, _, w, _| this.full_screen(w))),
            );
        v_flex()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(-12. * (1. - b)))
            .pt(px(72.))
            .opacity(b)
            .bg(shade(0., 0xe6))
            .child(
                v_flex()
                    .id("bar")
                    .occlude()
                    .on_hover(cx.listener(|this, on: &bool, _, _| this.on_bar = *on))
                    .h(px(CONTROLS))
                    .px_4()
                    .pt_2()
                    .pb_4()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(time(ui::clock(self.position)))
                            .child(
                                div()
                                    .id("seek-place")
                                    .relative()
                                    .flex_1()
                                    .on_hover(cx.listener(|this, on: &bool, _, cx| {
                                        this.on_seek = *on;
                                        if !on && this.dragged.is_none() {
                                            this.peek_at(None, cx);
                                        }
                                    }))
                                    .on_mouse_move(cx.listener(
                                        |this, e: &MouseMoveEvent, _, cx| {
                                            let b = this.seek_place.get();
                                            let x = (e.position.x - b.left()) / b.size.width;
                                            this.peek_at(Some(x.clamp(0., 1.)), cx);
                                        },
                                    ))
                                    .child({
                                        let place = self.seek_place.clone();
                                        canvas(move |b, _, _| place.set(b), |_, _, _, _| {})
                                            .absolute()
                                            .size_full()
                                    })
                                    .child(
                                        Slider::new(&self.seek)
                                            .disabled(!playing)
                                            .accessibility_label("Place in the film"),
                                    )
                                    .children(self.chapter_marks()),
                            )
                            .child(time(format!("-{}", ui::clock(self.length - self.position)))),
                    )
                    .child(row),
            )
    }

    /// The time under the mouse on the seek bar, with its picture if the
    /// server has one. The frame is there before the picture comes.
    fn peek(&self, window: &Window) -> Option<Div> {
        let part = self.peek.filter(|_| self.state == State::Playing)?;
        let at = part as f64 * self.length;
        let picture = self.strip.map(|s| {
            let tall = (PEEK * s.height as f32 / s.width as f32).round();
            let here = self.frame.as_ref().filter(|f| f.0 == s.at(at));
            let here = here.map(|f| f.1.clone());
            div()
                .relative()
                .overflow_hidden()
                .w(px(PEEK))
                .h(px(tall))
                .rounded(px(8.))
                .border_1()
                .border_color(theme::glass_hover())
                .bg(rgb(0x16181c))
                .when_some(here, |d, p| {
                    d.child(img(p).size_full().object_fit(ObjectFit::Cover))
                })
        });
        let chapter = chapter_at(&self.chapters, at).map(|c| c.name.clone());
        let chapter = chapter.filter(|n| !n.is_empty());
        let wide = match picture.is_some() || chapter.is_some() {
            true => PEEK,
            false => 72.,
        };
        let place = self.seek_place.get();
        let room = f32::from(window.viewport_size().width);
        let middle = f32::from(place.left()) + f32::from(place.size.width) * part;
        let left = (middle - wide / 2.).clamp(16., (room - wide - 16.).max(16.));
        Some(
            v_flex()
                .absolute()
                .left(px(left))
                .bottom(px(CONTROLS + 4.))
                .w(px(wide))
                .items_center()
                .gap_2()
                .opacity(self.bars.now())
                .children(picture)
                .child(
                    h_flex()
                        .max_w_full()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded(px(6.))
                        .bg(rgba(0x000000cc))
                        .text_size(px(ts::SMALL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .when_some(chapter, |d, n| d.child(div().min_w_0().truncate().child(n)))
                        .child(ui::clock(at)),
                ),
        )
    }

    fn skip_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (part, _) = self.part().filter(|_| self.panel.is_none())?;
        let words = format!("Skip {}", part.name());
        Some(
            div()
                .id("intro-place")
                .absolute()
                .right(px(24.))
                .bottom(px(self.above()))
                .occlude()
                .child(
                    ui::primary("intro", cx)
                        .icon(ui::icon("skip-forward"))
                        .label(words.clone())
                        .tooltip(format!("{words} (S)"))
                        .on_click(cx.listener(|this, _, _, _| this.skip_part())),
                ),
        )
    }

    /// The open panel, floating over the picture in the corner of its button.
    fn popup(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let v = self.pop.now();
        if v <= 0. {
            return None;
        }
        let size = window.viewport_size();
        let room = f32::from(size.height) - self.above() - 72.;
        let wide = f32::from(size.width) - 32.;
        let title = match self.drawn {
            Panel::Episodes => "Episodes",
            Panel::Audio => "Audio",
            Panel::Subtitles => "Subtitles",
            Panel::Quality => "Quality",
            Panel::Pace => "Speed and sleep timer",
            Panel::Info => "About this file",
        };
        let card = floating("popup", v)
            .right(px(16.))
            .bottom(px(self.above() - 16. * (1. - v)))
            .w(px(wide.min(match self.drawn {
                Panel::Episodes => 400.,
                Panel::Info => 440.,
                _ => 340.,
            })))
            .max_h(px(room.clamp(160., 560.)))
            .child(
                h_flex()
                    .h(px(52.))
                    .pl_4()
                    .pr_2()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        ui::round("shut", "x", "Close (Esc)", cx)
                            .on_click(cx.listener(|this, _, _, cx| this.shut(cx))),
                    ),
            );
        Some(match self.drawn {
            Panel::Episodes => card.h(px(room.clamp(160., 560.))).child(self.episodes(cx)),
            Panel::Audio => card.child(self.choices(true, cx)),
            Panel::Subtitles => card
                .child(self.choices(false, cx))
                .when(self.tracks.iter().any(|t| !t.audio && t.on), |d| {
                    d.child(self.subtitle_look(cx))
                }),
            Panel::Quality => card.child(self.qualities(cx)),
            Panel::Pace => card.child(self.pace(cx)),
            Panel::Info => card.child(self.info(cx)),
        })
    }

    fn episodes(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let list = uniform_list(
            "queue",
            self.queue.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let e = this.queue[i].clone();
                        let on = i == this.at;
                        let still = ui::art(&this.pictures, e.picture(Shape::Still), cx);
                        h_flex()
                            .id(i)
                            .w(px(384.))
                            .h(px(76.))
                            .mx_2()
                            .px_2()
                            .gap_3()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .when(on, |d| d.bg(theme::glass()))
                            .hover(|s| s.bg(theme::glass_hover()))
                            .child(
                                still
                                    .w(px(107.))
                                    .h(px(60.))
                                    .rounded(px(8.))
                                    .flex_shrink_0()
                                    .when_some(e.progress(), |d, p| d.child(ui::progress(p))),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(e.name.clone()),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .text_size(px(ts::SMALL))
                                            .text_color(theme::text_2())
                                            .child(e.code())
                                            .when(on, |d| {
                                                d.child(ui::icon("play").size(px(14.))).child("Now")
                                            })
                                            .when(!on && e.user_data.played, |d| {
                                                d.child(ui::icon("check").size(px(14.)))
                                                    .child("Watched")
                                            }),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if i != this.at {
                                    this.go(i, cx);
                                }
                            }))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.list)
        .size_full();
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .pb_2()
            .child(list)
            .vertical_scrollbar(&self.list)
    }

    fn qualities(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .px_2()
            .pb_3()
            .gap(px(2.))
            .children(QUALITIES.iter().enumerate().map(|(n, q)| {
                row(format!("quality-{n}").into(), q.name, self.quality == n)
                    .child(div().text_color(theme::text_2()).child(q.hint))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_quality(n, cx)))
            }))
            .child(
                div()
                    .px_3()
                    .pt_2()
                    .text_size(px(ts::SMALL))
                    .text_color(theme::text_2())
                    .child("Lower quality helps on a slow connection. Your server makes the smaller copy while you watch."),
            )
    }

    fn pace(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let part = |words: &'static str| {
            div()
                .px_3()
                .pt_2()
                .pb_1()
                .text_size(px(ts::SMALL))
                .text_color(theme::text_2())
                .child(words)
        };
        let stop = |id: SharedString, words: String, on: bool| {
            row(id, words, on).min_h(px(40.)).py_1().flex_shrink_0()
        };
        let now = self.sleep;
        v_flex()
            .id("pace")
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .pb_3()
            .child(part("Speed"))
            .child(h_flex().px_2().pb_2().gap_1().flex_shrink_0().children(
                SPEEDS.iter().enumerate().map(|(n, s)| {
                    ui::chip(("speed", n), format!("{s}×"), n == self.speed, cx)
                        .flex_1()
                        .px_0()
                        .on_click(cx.listener(move |this, _, _, cx| this.set_speed(n, cx)))
                }),
            ))
            .child(part("Stop by itself"))
            .child(
                stop("never".into(), "Never".into(), now == Sleep::Never)
                    .on_click(cx.listener(|this, _, _, cx| this.set_sleep(Sleep::Never, cx))),
            )
            .when(self.next().is_some(), |d| {
                d.child(
                    stop(
                        "episode".into(),
                        "After this episode".into(),
                        now == Sleep::Episode,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.set_sleep(Sleep::Episode, cx))),
                )
            })
            .children([15, 30, 60].map(|m| {
                let on = matches!(now, Sleep::At(_, n) if n == m);
                let left = self.minutes.filter(|_| on);
                let id = SharedString::from(format!("in-{m}"));
                stop(id, format!("In {m} minutes"), on)
                    .when_some(left, |d, n| {
                        d.child(
                            div()
                                .text_color(theme::text_2())
                                .child(format!("{n} min left")),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let then = Instant::now() + Duration::from_secs(m * 60);
                        this.set_sleep(Sleep::At(then, m), cx)
                    }))
            }))
    }

    fn set_sleep(&mut self, sleep: Sleep, cx: &mut Context<Self>) {
        self.sleep = sleep;
        self.minutes = sleep.minutes(Instant::now());
        self.slept = false;
        cx.notify();
    }

    fn choices(&self, audio: bool, cx: &mut Context<Self>) -> Div {
        let some = self.tracks.iter().filter(|t| t.audio == audio);
        let off = !some.clone().any(|t| t.on);
        let none = some.clone().count() == 0;
        let list = v_flex()
            .id("choices")
            .max_h_full()
            .overflow_y_scroll()
            .track_scroll(&self.choices)
            .px_2()
            .pb_3()
            .gap(px(2.))
            .when(audio && none, |l| {
                l.child(
                    div()
                        .p_3()
                        .text_color(theme::text_2())
                        .child("This file has no sound."),
                )
            })
            .when(!audio, |l| {
                let drawn = self.smaller.as_ref().is_some_and(|s| s.drawn);
                let name = match none {
                    true if drawn => "None in this quality",
                    true => "This file has none",
                    false => "Off",
                };
                l.child(
                    row("sub-off".into(), name, off)
                        .on_click(cx.listener(|this, _, _, cx| this.choose(false, None, cx))),
                )
            })
            .children(some.map(|t| {
                let id = t.id;
                let how = match t.id {
                    i if i < 0 && t.on => "Loading",
                    _ if !t.audio && self.lost.as_ref() == Some(&t.key) => "Did not load",
                    _ => "",
                };
                row(format!("{audio}{id}").into(), t.name.clone(), t.on)
                    .child(div().text_color(theme::text_2()).child(how))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(audio, Some(id), cx)))
            }))
            .when(
                !audio && self.smaller.as_ref().is_some_and(|s| s.drawn),
                |l| {
                    l.child(
                        div()
                            .px_3()
                            .pt_2()
                            .text_size(px(ts::SMALL))
                            .text_color(theme::text_2())
                            .child(
                                "Some subtitles of this file only work in the original quality.",
                            ),
                    )
                },
            );
        v_flex()
            .relative()
            .min_h_0()
            .child(list)
            .vertical_scrollbar(&self.choices)
    }

    /// Size and timing, one line each.
    fn subtitle_look(&self, cx: &mut Context<Self>) -> Div {
        let step = |id: &'static str,
                    words: &'static str,
                    value: String,
                    less: &'static str,
                    more: &'static str,
                    by: (i32, i32),
                    cx: &mut Context<Self>| {
            let smaller = cx.listener(move |this, _, _, cx| {
                this.adjust_subtitles(-by.0, -by.1, cx);
                cx.notify();
            });
            let bigger = cx.listener(move |this, _, _, cx| {
                this.adjust_subtitles(by.0, by.1, cx);
                cx.notify();
            });
            h_flex()
                .h(px(44.))
                .pl_4()
                .pr_2()
                .child(div().flex_1().child(words))
                .child(
                    ui::round(SharedString::from(format!("{id}-less")), "minus", less, cx)
                        .on_click(smaller),
                )
                .child(div().w(px(64.)).text_center().child(value))
                .child(
                    ui::round(SharedString::from(format!("{id}-more")), "plus", more, cx)
                        .on_click(bigger),
                )
        };
        let delay = match self.choice.delay {
            0 => "0 s".to_owned(),
            d => format!("{:+.1} s", d as f32 / 10.),
        };
        v_flex()
            .flex_shrink_0()
            .py_2()
            .border_t_1()
            .border_color(theme::glass())
            .child(step(
                "size",
                "Size",
                format!("{} %", self.subtitle_size),
                "Smaller",
                "Bigger",
                (10, 0),
                cx,
            ))
            .child(step(
                "delay",
                "Timing",
                delay,
                "Show them earlier",
                "Show them later",
                (0, 1),
                cx,
            ))
            .child(
                div()
                    .px_4()
                    .pb_2()
                    .text_size(px(ts::SMALL))
                    .text_color(theme::text_2())
                    .child(match self.item().series_id {
                        Some(_) => "The timing is kept for every episode of this show.",
                        None => "The timing is kept for this film.",
                    }),
            )
    }

    fn adjust_subtitles(&mut self, size: i32, delay: i32, cx: &mut Context<Self>) {
        self.subtitle_size = (self.subtitle_size + size).clamp(50, 200);
        let size = self.subtitle_size;
        settings::change(cx, |s| s.subtitle_size = size);
        self.set(
            "sub-scale",
            &format!("{:.2}", self.subtitle_size as f32 / 100.),
        );
        if delay == 0 {
            return;
        }
        self.choice.delay = (self.choice.delay + delay).clamp(-300, 300);
        self.set_delay();
        // One message for a row of presses.
        self.unkept = Some((self.whole(), self.choice.clone()));
        self.keeping = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            let _ = this.update(cx, |this, cx| this.keep_now(cx));
        });
    }

    fn set_delay(&self) {
        self.set(
            "sub-delay",
            &format!("{:.1}", self.choice.delay as f32 / 10.),
        );
    }

    fn keep_now(&mut self, cx: &mut Context<Self>) {
        if let Some((whole, choice)) = self.unkept.take() {
            let library = self.library.clone();
            // Only a convenience: the timing works now even if this fails.
            cx.background_executor()
                .spawn(async move {
                    let _ = library.set_choice(&whole, &choice);
                })
                .detach();
        }
    }

    fn info(&self, cx: &mut Context<Self>) -> Div {
        let parts = self.details();
        let all = parts
            .iter()
            .map(|(part, l)| {
                let l: Vec<_> = l
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", v.replace('\n', "; ")))
                    .collect();
                format!("{part}\n{}", l.join("\n"))
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let list = v_flex()
            .id("details")
            .max_h_full()
            .overflow_y_scroll()
            .track_scroll(&self.choices)
            .px_4()
            .pb_3()
            .gap_2()
            .children(parts.into_iter().enumerate().flat_map(|(i, (part, l))| {
                let head = div()
                    .when(i > 0, |d| d.mt_4())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(part);
                let rows = l.into_iter().map(|(what, value)| {
                    h_flex()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .w(px(112.))
                                .flex_shrink_0()
                                .text_color(theme::text_2())
                                .child(what),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .children(value.lines().map(|l| div().child(l.to_owned()))),
                        )
                });
                std::iter::once(head).chain(rows).collect::<Vec<_>>()
            }));
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .vertical_scrollbar(&self.choices),
            )
            .child(
                h_flex()
                    .p_3()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(theme::glass())
                    .child(
                        ui::quiet("copy-details", cx)
                            .h(px(36.))
                            .w(px(128.))
                            .icon(ui::icon(if self.copied { "check" } else { "copy" }))
                            .label(if self.copied { "Copied" } else { "Copy all" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(all.clone()));
                                this.copied = true;
                                cx.notify();
                            })),
                    ),
            )
    }

    fn choose(&mut self, audio: bool, id: Option<i64>, cx: &mut Context<Self>) {
        self.pick(audio, id);
        let key = self
            .tracks
            .iter()
            .find(|t| t.audio == audio && Some(t.id) == id)
            .map_or("no".to_owned(), |t| t.key.clone());
        if !audio {
            self.lost = None;
        }
        for c in [&mut self.choice, &mut self.want] {
            let one = if audio {
                &mut c.audio
            } else {
                &mut c.subtitles
            };
            *one = Some(key.clone());
        }
        let (library, whole, choice) = (self.library.clone(), self.whole(), self.choice.clone());
        // This takes the timing along.
        self.unkept = None;
        let keep = cx.background_executor().spawn(async move {
            // Only a convenience: the choice works now even if this fails.
            let _ = library.set_choice(&whole, &choice);
        });
        if audio && self.smaller.is_some() {
            // Another sound needs another copy, made after the choice is kept.
            cx.spawn(async move |this, cx| {
                keep.await;
                let _ = this.update(cx, |this, cx| this.reopen(cx));
            })
            .detach();
        } else {
            keep.detach();
        }
        cx.notify();
    }

    fn pick(&mut self, audio: bool, id: Option<i64>) {
        let value = id.map_or("no".to_owned(), |i| i.to_string());
        if !audio {
            self.fetching = None;
        }
        match &mut self.smaller {
            Some(s) if audio => s.sound = id,
            _ if id.is_some_and(|i| i < 0) => {
                let mut s = self.subtitles.iter().enumerate();
                let s = s.find(|(n, _)| Some(waiting(*n)) == id);
                if let (Some((n, s)), Some(e)) = (s, &self.engine) {
                    self.fetching = Some(s.key.clone());
                    e.set("sid", "no");
                    e.fetch_subtitles(n, &s.url, &s.name, &s.lang);
                }
            }
            _ => self.set(if audio { "aid" } else { "sid" }, &value),
        }
        for t in self.tracks.iter_mut().filter(|t| t.audio == audio) {
            t.on = Some(t.id) == id;
        }
    }

    /// The same tracks as last time, now that this file's are known.
    fn choose_again(&mut self) {
        for (audio, want) in [
            (true, self.want.audio.clone()),
            (false, self.want.subtitles.clone()),
        ] {
            let Some(want) = want else {
                continue;
            };
            if want == "no" {
                // Fetched subtitles may come after somebody switched them off.
                if self.tracks.iter().any(|t| t.audio == audio && t.on) {
                    self.pick(audio, None);
                }
                continue;
            }
            if audio && self.smaller.is_some() {
                continue;
            }
            if let Some(id) = same_track(&self.tracks, audio, &want) {
                self.pick(audio, Some(id));
            }
        }
    }
}

/// The number of subtitles that are not fetched yet.
fn waiting(place: usize) -> i64 {
    -1 - place as i64
}

/// The track with this key, or the first in the same language. `None` when
/// the right one is on already, or there is none.
fn same_track(tracks: &[Track], audio: bool, want: &str) -> Option<i64> {
    let of = tracks.iter().filter(|t| t.audio == audio);
    let best = lang::best(of, |t| (t.audio, &t.key, t.forced), want)?;
    (!best.on).then_some(best.id)
}

/// One line to choose in a panel.
fn row(id: SharedString, name: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    h_flex()
        .id(id)
        .min_h(px(44.))
        .py_2()
        .px_3()
        .gap_3()
        .rounded(px(8.))
        .cursor_pointer()
        .when(on, |d| d.bg(theme::glass()))
        .hover(|s| s.bg(theme::glass_hover()))
        .child(
            div()
                .size(px(16.))
                .flex_shrink_0()
                .when(on, |d| d.child(ui::icon("check").size(px(16.)))),
        )
        .child(div().flex_1().min_w_0().child(name.into()))
}

/// Darkness that runs out, for words to stand on.
fn shade(angle: f32, strong: u32) -> Background {
    linear_gradient(
        angle,
        linear_color_stop(rgba(strong), 0.),
        linear_color_stop(rgba(0x00000000), 1.),
    )
}

/// A card over the picture, in the corner of the buttons that open one.
fn floating(id: &'static str, v: f32) -> Stateful<Div> {
    ui::floating(id, v).right(px(24.))
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let moves = [
            &self.bars,
            &self.pop,
            &self.curtain,
            &self.next_card,
            &self.pulse,
        ];
        if moves.iter().any(|m| m.moving()) {
            window.request_animation_frame();
        }
        let size = window.viewport_size();
        let console = console::shared(cx);
        let taken = console.as_ref().map_or(0., |c| c.read(cx).taken(size));
        self.lift_subtitles(size.height.into(), taken);
        let bars = self.bars.now() > 0.;
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(self.stage(cx))
            .children(self.curtain(cx))
            .children(self.pulse())
            .when(bars, |d| {
                d.child(self.head(window, cx))
                    .child(self.controls(window, cx))
            })
            // Under everything that asks for an answer.
            .children(console.map(|c| console::place(c, self.above(), size)))
            .children(self.skip_button(cx))
            .children(self.next_card(cx))
            .children(self.popup(window, cx))
            .when(bars, |d| d.children(self.peek(window)))
    }
}

#[cfg(test)]
mod tests {
    use super::{chapter_at, chapter_jump, part_at, same_track, Chapter, Mark, Skip, Sleep, Track};
    use std::time::{Duration, Instant};

    #[test]
    fn a_recap_and_the_intro_after_it_are_two_parts() {
        let mark = |kind: &str, from: i64, to: i64| -> Mark {
            serde_json::from_value(serde_json::json!({
                "Type": kind, "StartTicks": from * 10_000_000, "EndTicks": to * 10_000_000
            }))
            .unwrap()
        };
        let l = [
            mark("Outro", 0, 5),
            mark("Recap", 0, 40),
            mark("Intro", 40, 100),
        ];
        assert_eq!(part_at(&l, 3.), Some((Skip::Recap, 40.)));
        assert_eq!(part_at(&l, 39.5), None, "nothing left to skip");
        assert_eq!(part_at(&l, 40.), Some((Skip::Intro, 100.)));
        assert_eq!(part_at(&l, 120.), None);
    }

    #[test]
    fn jumps_between_chapters() {
        let l = [0, 60, 300].map(|s: i64| -> Chapter {
            serde_json::from_value(serde_json::json!({
                "StartPositionTicks": s * 10_000_000, "Name": s.to_string()
            }))
            .unwrap()
        });
        assert_eq!(chapter_at(&l, 299.).unwrap().name, "60");
        assert_eq!(chapter_jump(&l, 60., true), Some(300.));
        assert_eq!(chapter_jump(&l, 301., true), None, "the last one");
        assert_eq!(chapter_jump(&l, 100., false), Some(60.), "its own start");
        assert_eq!(chapter_jump(&l, 61., false), Some(0.), "just begun");
        assert_eq!(chapter_jump(&l, 1., false), None);
    }

    #[test]
    fn the_sleep_timer_counts_whole_minutes() {
        let now = Instant::now();
        let at = |s| Sleep::At(now + Duration::from_secs(s), 30).minutes(now);
        assert_eq!((at(1800), at(61), at(60)), (Some(30), Some(2), Some(1)));
        assert_eq!(at(0), Some(1), "never 0");
        assert_eq!(Sleep::Episode.minutes(now), None);
    }

    #[test]
    fn finds_the_same_track_in_another_episode() {
        let t = |audio, id, key: &str, on| Track {
            audio,
            id,
            name: String::new(),
            key: key.into(),
            on,
            forced: false,
            beside: None,
        };
        let l = [
            t(true, 1, "eng|", true),
            t(true, 2, "jpn|Stereo", false),
            t(false, 1, "eng|Signs", true),
            t(false, 2, "eng|Full", false),
        ];
        assert_eq!(same_track(&l, true, "jpn|Surround"), Some(2));
        assert_eq!(same_track(&l, true, "eng|"), None, "is on already");
        assert_eq!(same_track(&l, true, "hin|"), None, "not there");
        assert_eq!(same_track(&l, false, "eng|Full"), Some(2));
        assert_eq!(same_track(&l, false, "|"), None);
    }
}
