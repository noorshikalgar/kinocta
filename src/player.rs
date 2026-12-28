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
use crate::library::{Choice, Item, Library, Playable, Shape, Strip};
use crate::motion::{Motion, QUICK};
use crate::mpv::{pane, Event, Mpv, Rect, Track};
use crate::pictures::{self, Pictures};
use crate::theme::{self, size as ts};
use crate::ui;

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
    Info,
}

/// The player is done. What was seen, as (id, seconds, watched to the end).
pub struct Closed(pub Vec<(String, f64, bool)>);

type Report = (&'static str, String, String, f64, bool);

pub struct Player {
    library: Library,
    pictures: Entity<Pictures>,
    queue: Arc<Vec<Item>>,
    at: usize,
    start: f64,
    engine: Option<Mpv>,
    state: State,
    source: String,
    marks: Vec<(bool, f64, f64)>,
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
    choice: Choice,
    subtitle_size: i32,
    subtitle_delay: i32,
    facts: Vec<(&'static str, String)>,
    facts_at: Instant,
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
    /// Sheets of small pictures, the oldest first. `None` did not come.
    sheets: Vec<(u32, Option<image::RgbaImage>)>,
    /// The one small picture on screen, cut out of its sheet. Whole sheets
    /// are too big to draw.
    frame: Option<((u32, u32, u32), Arc<RenderImage>)>,
    asked: Option<(u32, Task<()>)>,
    /// Subtitle files beside the film, waiting for it to load.
    subtitles: Vec<(String, String, String)>,
    shown: bool,
    stage: Rc<Stage>,
    list: UniformListScrollHandle,
    choices: ScrollHandle,
    focus: FocusHandle,
    opening: Task<()>,
    _tick: Task<()>,
    _watch: Vec<Subscription>,
}

/// Where the video is: under our whole window. It never moves for controls.
#[derive(Default)]
struct Stage {
    pane: Cell<Option<isize>>,
    now: Cell<Option<Rect>>,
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
        pane::pointer(true);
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
        let watch = vec![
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
            for (what, id, source, at, paused) in heard {
                let _ = teller.report(what, &id, &source, at, paused);
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self {
            engine: Mpv::new(window),
            library,
            pictures,
            queue,
            at,
            start,
            state: State::Opening,
            source: String::new(),
            marks: vec![],
            position: start,
            length: 0.,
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
            subtitle_size: 100,
            subtitle_delay: 0,
            facts: vec![],
            facts_at: Instant::now(),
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
            sheets: vec![],
            frame: None,
            asked: None,
            subtitles: vec![],
            shown: false,
            stage: Rc::default(),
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
        self.marks.clear();
        self.tracks.clear();
        self.source.clear();
        self.forget_sheets(cx);
        self.keep_credits = false;
        self.state = State::Opening;
        self.curtain.go(1., QUICK);
        self.wake();
        if self.engine.is_none() {
            self.state = State::Failed(
                "Video cannot be played on this computer yet".into(),
                "The video library (libmpv-2.dll) is missing. Put it beside the app and try again."
                    .into(),
            );
            return;
        }
        let (library, id) = (self.library.clone(), self.item().id.clone());
        let whole = self.whole();
        self.opening = cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    (
                        library.playable(&id),
                        library.marks(&id),
                        library.choice(&whole),
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.choice = r.2;
                this.opened(r.0, r.1, cx)
            });
        });
        cx.notify();
    }

    fn opened(
        &mut self,
        p: Result<Playable>,
        marks: Vec<(bool, f64, f64)>,
        cx: &mut Context<Self>,
    ) {
        self.marks = marks;
        match (p, &self.engine) {
            (Ok(p), Some(e)) => {
                // The languages of last time, before the first sound.
                let lang = |c: &Option<String>| {
                    let c = c.as_deref().unwrap_or("");
                    c.split('|').next().unwrap_or("").to_owned()
                };
                let off = self.choice.subtitles.as_deref() == Some("no");
                e.set("aid", "auto");
                e.set("sid", if off { "no" } else { "auto" });
                e.set("alang", &lang(&self.choice.audio));
                let slang = if off {
                    String::new()
                } else {
                    lang(&self.choice.subtitles)
                };
                e.set("slang", &slang);
                e.open(&p.url, &self.library.client.authorization(), self.start);
                self.source = p.source;
                self.strip = p.strip;
                self.subtitles = p.subtitles;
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
        cx.notify();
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

    fn play_next(&mut self, cx: &mut Context<Self>) {
        if self.next().is_some() {
            self.leave(false);
            self.at += 1;
            self.open(0., cx);
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(false);
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.stage.pane.set(None);
        self.engine = None;
        self.forget_sheets(cx);
        pane::pointer(true);
        cx.emit(Closed(std::mem::take(&mut self.seen)));
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let events = self.engine.as_ref().map_or(vec![], Mpv::events);
        // With nothing on the picture there is nothing to draw again.
        let quiet = |e: &Event| matches!(e, Event::Number("time-pos", _));
        let mut changed = events.iter().any(|e| !quiet(e))
            || (!events.is_empty() && (self.bars.to() > 0. || self.next_card.to() > 0.));
        for e in events {
            match e {
                Event::Loaded => {
                    self.state = State::Playing;
                    self.report("");
                    for (url, title, lang) in std::mem::take(&mut self.subtitles) {
                        self.run(&["sub-add", &url, "auto", &title, &lang]);
                    }
                    self.wake();
                }
                Event::Shown => self.curtain.go(0., CURTAIN),
                Event::Ended => {
                    self.leave(true);
                    if self.next().is_some() {
                        self.at += 1;
                        self.open(0., cx);
                    } else {
                        return self.close(window, cx);
                    }
                }
                Event::Failed(why) => {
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
                        self.report("/Progress");
                    }
                    "mute" => self.muted = n != 0.,
                    "paused-for-cache" => self.waiting = n != 0.,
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
            self.read_facts();
            changed = true;
        }
        let bars = if self.resting() { 0. } else { 1. };
        let card = if self.next().is_some() && self.at_the_end() {
            1.
        } else {
            0.
        };
        changed |= bars != self.bars.to() || card != self.next_card.to();
        self.bars.go(bars, QUICK);
        self.next_card.go(card, QUICK);
        pane::pointer(bars > 0.);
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

    fn read_facts(&mut self) {
        self.facts = self.engine.as_ref().map_or(vec![], Mpv::facts);
        self.facts_at = Instant::now();
    }

    fn read_tracks(&self) -> Vec<Track> {
        self.engine.as_ref().map_or(vec![], Mpv::tracks)
    }

    fn resting(&self) -> bool {
        let long = if self.on_bar { REST_ON_BAR } else { REST };
        !self.paused
            && self.panel.is_none()
            && self.state == State::Playing
            && self.moved.0.elapsed() > long
    }

    /// Subtitles stand above the controls while those are there.
    fn lift_subtitles(&mut self, tall: f32) {
        let line = (100. - 100. * CONTROLS / tall.max(1.) * self.bars.now()).round() as i32;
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
            Panel::Info => self.read_facts(),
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
            "e" if self.queue.len() > 1 => self.show(Panel::Episodes, cx),
            "a" => self.show(Panel::Audio, cx),
            "c" => self.show(Panel::Subtitles, cx),
            "i" => self.show(Panel::Info, cx),
            "s" => self.skip_intro(),
            "escape" => {
                if self.panel.is_some() {
                    self.shut(cx);
                } else if window.is_fullscreen() {
                    self.full_screen(window);
                } else {
                    return self.close(window, cx);
                }
            }
            _ => return,
        }
        self.wake();
        cx.stop_propagation();
        cx.notify();
    }

    fn intro_end(&self) -> Option<f64> {
        self.marks
            .iter()
            .find(|m| !m.0 && (m.1..m.2 - 1.).contains(&self.position))
            .map(|m| m.2)
    }

    fn skip_intro(&mut self) {
        if let Some(end) = self.intro_end() {
            self.run(&["seek", &format!("{end:.3}"), "absolute+exact"]);
        }
    }

    fn at_the_end(&self) -> bool {
        if self.state != State::Playing || self.length < 120. || self.keep_credits {
            return false;
        }
        let credits = self.marks.iter().find(|m| m.0).map(|m| m.1);
        self.position >= credits.unwrap_or(self.length - NEARLY)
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
                            .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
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
                    move |b, w, _| stage.arrange(b, w.scale_factor()),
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
        let words =
            match &self.state {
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
                            .child(ui::primary("again", cx).label("Try again").on_click(
                                cx.listener(|this, _, w, cx| {
                                    if this.engine.is_none() {
                                        this.engine = Mpv::new(w);
                                    }
                                    let at = this.position;
                                    this.open(at, cx);
                                }),
                            ))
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
        let left = ui::clock(self.length - self.position);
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
                                .child(
                                    div()
                                        .text_color(theme::text_2())
                                        .child(format!("Next episode in {left}")),
                                )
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
                    .child(if self.waiting {
                        "Loading more of the film"
                    } else {
                        ""
                    }),
            )
            .when(self.queue.len() > 1, |d| {
                d.child(door(Panel::Episodes, "list-video", "Episodes (E)", cx))
            })
            .child(door(Panel::Audio, "audio-lines", "Audio (A)", cx))
            .child(door(Panel::Subtitles, "captions", "Subtitles (C)", cx))
            .child(door(Panel::Info, "info", "About this file (I)", cx))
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
                                    ),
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
        let wide = if picture.is_some() { PEEK } else { 72. };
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
                    div()
                        .px_2()
                        .py_1()
                        .rounded(px(6.))
                        .bg(rgba(0x000000cc))
                        .text_size(px(ts::SMALL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(ui::clock(at)),
                ),
        )
    }

    fn intro_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.intro_end().filter(|_| self.panel.is_none())?;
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
                        .label("Skip intro")
                        .tooltip("Skip intro (S)")
                        .on_click(cx.listener(|this, _, _, _| this.skip_intro())),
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
            Panel::Info => "About this file",
        };
        let card = floating("popup", v)
            .right(px(16.))
            .bottom(px(self.above() - 16. * (1. - v)))
            .w(px(wide.min(if self.drawn == Panel::Episodes {
                400.
            } else {
                340.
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
            Panel::Info => card.child(self.info()),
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

    fn choices(&self, audio: bool, cx: &mut Context<Self>) -> Div {
        let row = |id: SharedString, name: String, on: bool| {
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
                .child(div().flex_1().min_w_0().child(name))
        };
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
                let name = if none { "This file has none" } else { "Off" };
                l.child(
                    row("sub-off".into(), name.into(), off)
                        .on_click(cx.listener(|this, _, _, cx| this.choose(false, None, cx))),
                )
            })
            .children(some.map(|t| {
                let id = t.id;
                row(format!("{audio}{id}").into(), t.name.clone(), t.on)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(audio, Some(id), cx)))
            }));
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
                this.adjust_subtitles(-by.0, -by.1);
                cx.notify();
            });
            let bigger = cx.listener(move |this, _, _, cx| {
                this.adjust_subtitles(by.0, by.1);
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
        let delay = match self.subtitle_delay {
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
    }

    fn adjust_subtitles(&mut self, size: i32, delay: i32) {
        self.subtitle_size = (self.subtitle_size + size).clamp(50, 200);
        self.subtitle_delay = (self.subtitle_delay + delay).clamp(-300, 300);
        self.set(
            "sub-scale",
            &format!("{:.2}", self.subtitle_size as f32 / 100.),
        );
        self.set(
            "sub-delay",
            &format!("{:.1}", self.subtitle_delay as f32 / 10.),
        );
    }

    fn info(&self) -> Div {
        v_flex()
            .px_4()
            .pb_4()
            .gap_2()
            .when(self.facts.is_empty(), |d| {
                d.text_color(theme::text_2()).child("Nothing is playing.")
            })
            .children(self.facts.iter().map(|(what, value)| {
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .w(px(104.))
                            .flex_shrink_0()
                            .text_color(theme::text_2())
                            .child(*what),
                    )
                    .child(div().flex_1().min_w_0().child(value.clone()))
            }))
    }

    fn choose(&mut self, audio: bool, id: Option<i64>, cx: &mut Context<Self>) {
        self.pick(audio, id);
        let key = self
            .tracks
            .iter()
            .find(|t| t.audio == audio && Some(t.id) == id)
            .map_or("no".to_owned(), |t| t.key.clone());
        if audio {
            self.choice.audio = Some(key);
        } else {
            self.choice.subtitles = Some(key);
        }
        let (library, whole, choice) = (self.library.clone(), self.whole(), self.choice.clone());
        cx.background_executor()
            .spawn(async move {
                // Only a convenience: the choice works now even if this fails.
                let _ = library.set_choice(&whole, &choice);
            })
            .detach();
        cx.notify();
    }

    fn pick(&mut self, audio: bool, id: Option<i64>) {
        let value = id.map_or("no".to_owned(), |i| i.to_string());
        self.set(if audio { "aid" } else { "sid" }, &value);
        for t in self.tracks.iter_mut().filter(|t| t.audio == audio) {
            t.on = Some(t.id) == id;
        }
    }

    /// The same tracks as last time, now that this file's are known.
    fn choose_again(&mut self) {
        for (audio, want) in [
            (true, self.choice.audio.clone()),
            (false, self.choice.subtitles.clone()),
        ] {
            let Some(want) = want.filter(|w| w != "no") else {
                continue;
            };
            if let Some(id) = same_track(&self.tracks, audio, &want) {
                self.pick(audio, Some(id));
            }
        }
    }
}

/// The track with this key, or the first in the same language. `None` when
/// the right one is on already, or there is none.
fn same_track(tracks: &[Track], audio: bool, want: &str) -> Option<i64> {
    let lang = |k: &str| k.split('|').next().unwrap_or("").to_owned();
    let of = || tracks.iter().filter(|t| t.audio == audio);
    let best = of().find(|t| t.key == want).or_else(|| {
        let l = lang(want);
        of().find(|t| !l.is_empty() && lang(&t.key) == l)
    })?;
    (!best.on).then_some(best.id)
}

/// Darkness that runs out, for words to stand on.
fn shade(angle: f32, strong: u32) -> Background {
    linear_gradient(
        angle,
        linear_color_stop(rgba(strong), 0.),
        linear_color_stop(rgba(0x00000000), 1.),
    )
}

/// A card over the picture.
fn floating(id: &'static str, v: f32) -> Stateful<Div> {
    v_flex()
        .id(id)
        .absolute()
        .right(px(24.))
        .occlude()
        .overflow_hidden()
        .opacity(v)
        .rounded(px(16.))
        .bg(rgba(0x16181cf2))
        .border_1()
        .border_color(theme::glass())
        .shadow_lg()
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
        self.lift_subtitles(window.viewport_size().height.into());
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
            .children(self.intro_button(cx))
            .children(self.next_card(cx))
            .children(self.popup(window, cx))
            .when(bars, |d| d.children(self.peek(window)))
    }
}

#[cfg(test)]
mod tests {
    use super::{same_track, Track};

    #[test]
    fn finds_the_same_track_in_another_episode() {
        let t = |audio, id, key: &str, on| Track {
            audio,
            id,
            name: String::new(),
            key: key.into(),
            on,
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
