//! The film goes on while somebody looks around: in a bar under the pages, or
//! in a small window of its own (`corner`).

use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, Disableable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{corner, Player, State};
use crate::desk;
use crate::library::Shape;
use crate::mpv::pane;
use crate::settings::{self, Escape};
use crate::theme::{self, size as ts};
use crate::ui;

/// How tall the bar is.
pub const BAR: f32 = 88.;

/// Where the player is.
pub(super) enum Place {
    /// It fills the window.
    Full,
    Bar,
    /// `None` while its window is being made.
    Corner(Option<AnyWindowHandle>),
}

/// The player became small, or big again.
pub struct Moved;

impl EventEmitter<Moved> for Player {}

/// The buttons and the words of the small window, from the lower edge.
const CONTROLS_HIGH: f32 = 62.;

impl Player {
    pub fn full(&self) -> bool {
        matches!(self.place, Place::Full)
    }

    pub fn plays(&self, id: &str) -> bool {
        self.item().id == id
    }

    /// Back to the library, the way it was chosen in Settings.
    pub(super) fn step_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match settings::get(cx).escape {
            Escape::Close => self.close(window, cx),
            _ if matches!(self.state, State::Failed(..)) => self.close(window, cx),
            how => self.shrink(how, window, cx),
        }
    }

    pub fn shrink(&mut self, how: Escape, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        if self.panel.is_some() {
            self.shut(cx);
        }
        self.leave_corner(cx);
        self.on_bar = false;
        self.on_seek = false;
        self.peek_at(None, cx);
        pane::pointer(true);
        desk::lights(self.home.0, true);
        // The controls they stood above are gone.
        self.line = 100;
        self.set("sub-pos", "100");
        self.stage.now.set(None);
        self.place = Place::Bar;
        if how == Escape::Corner {
            self.place = Place::Corner(None);
            let player = cx.entity();
            // Its first picture is drawn at once, and that reads the player.
            window.defer(cx, move |window, cx| corner::open(player, window, cx));
        }
        cx.emit(Moved);
        cx.notify();
    }

    pub fn grow(&mut self, cx: &mut Context<Self>) {
        if self.full() {
            return;
        }
        if matches!(self.place, Place::Corner(_)) {
            // The big window may be behind others, or down in the taskbar.
            let big = self.home.1;
            cx.defer(move |cx| {
                let _ = big.update(cx, |_, w, _| w.activate_window());
            });
        }
        self.leave_corner(cx);
        self.peek = None;
        self.stage.now.set(None);
        self.place = Place::Full;
        self.wake();
        cx.emit(Moved);
        cx.notify();
    }

    /// The video goes back to the big window before the small one is gone.
    pub(super) fn leave_corner(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.place, Place::Corner(_)) {
            return;
        }
        self.stage.host.set(self.home.0);
        if let Some(video) = self.stage.pane.get() {
            pane::adopt(video, self.home.0);
        }
        if let Place::Corner(Some(w)) = std::mem::replace(&mut self.place, Place::Bar) {
            // This may have started with a click in that very window.
            cx.defer(move |cx| {
                let _ = w.update(cx, |_, w, _| w.remove_window());
            });
        }
    }

    /// Keys while the small window has them.
    pub(super) fn small_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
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
            "n" => self.play_next(cx),
            "p" => self.play_previous(cx),
            "s" => self.skip_part(),
            "f" | "enter" => self.grow(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The subtitles make room for the controls of the small window.
    /// `tall`: the picture, if they are there. They are as high in a big
    /// window as in a small one, so there it is a smaller part.
    pub(super) fn lift(&mut self, tall: Option<f32>) {
        let line = above_controls(tall);
        if self.line != line {
            self.line = line;
            self.set("sub-pos", &line.to_string());
        }
    }

    /// The film's name, and under it where it is. `short`: without the name
    /// of the episode.
    pub(super) fn words(&self, short: bool) -> (String, String) {
        let i = self.item();
        let mut more = match i.code() {
            c if c.is_empty() => String::new(),
            c if short => format!("{c}  ·  "),
            c => format!("{c}  {}  ·  ", i.name),
        };
        match &self.state {
            State::Failed(what, _) => more = what.to_string(),
            State::Opening => more += "Opening",
            State::Playing if self.waiting => more += "Loading more of the film",
            // The mouse is on the line: where a click goes.
            State::Playing if self.peek.is_some() => {
                let at = self.peek.unwrap_or(0.) as f64 * self.length;
                more += &format!("{} of {}", ui::clock(at), ui::clock(self.length));
            }
            State::Playing => {
                more += &format!("{} left", ui::clock(self.length - self.position));
            }
        }
        (i.title().to_owned(), more)
    }

    /// The place for the video. The artwork is on it until there is a picture.
    pub(super) fn screen(&self, cx: &mut Context<Self>) -> Div {
        let stage = self.stage.clone();
        let place = canvas(
            move |b, w, _| stage.arrange(b, desk::scale(w)),
            |_, _, _, _| {},
        );
        let c = self.curtain.now();
        let art = self.item().picture(Shape::Backdrop);
        div()
            .overflow_hidden()
            .child(place.absolute().size_full())
            .when(c > 0., |d| {
                d.child(
                    ui::art(&self.pictures, art, cx)
                        .absolute()
                        .size_full()
                        .bg(theme::panel())
                        .opacity(c),
                )
            })
    }

    pub(super) fn part_done(&self) -> f32 {
        match self.length > 0. {
            true => (self.position / self.length).clamp(0., 1.) as f32,
            false => 0.,
        }
    }

    pub(super) fn pause_button(&self, cx: &mut Context<Self>) -> Button {
        let (icon, tip) = match self.paused {
            true => ("play", "Play"),
            false => ("pause", "Pause"),
        };
        ui::round("small-pp", icon, tip, cx)
            .disabled(self.state != State::Playing)
            .on_click(cx.listener(|this, _, _, _| this.toggle_pause()))
    }

    pub(super) fn close_button(&self, cx: &mut Context<Self>) -> Button {
        ui::round("small-close", "x", "Stop and close", cx)
            .on_click(cx.listener(|this, _, w, cx| this.close(w, cx)))
    }

    pub(super) fn small_buttons(&self, cx: &mut Context<Self>) -> Div {
        let playing = self.state == State::Playing;
        h_flex()
            .gap_1()
            .flex_shrink_0()
            .child(
                ui::round("small-less", "rotate-ccw", "10 seconds back", cx)
                    .disabled(!playing)
                    .on_click(cx.listener(|this, _, _, _| this.skip(-10.))),
            )
            .child(self.pause_button(cx))
            .child(
                ui::round("small-more", "rotate-cw", "30 seconds on", cx)
                    .disabled(!playing)
                    .on_click(cx.listener(|this, _, _, _| this.skip(30.))),
            )
            .when(self.next().is_some(), |d| {
                d.child(
                    ui::round("small-next", "skip-forward", "Next episode", cx)
                        .on_click(cx.listener(|this, _, _, cx| this.play_next(cx))),
                )
            })
    }

    pub(super) fn doors(&self, cx: &mut Context<Self>) -> Div {
        h_flex()
            .gap_1()
            .flex_shrink_0()
            .child(
                ui::round("small-grow", "maximize-2", "Back to the big player", cx)
                    .on_click(cx.listener(|this, _, _, cx| this.grow(cx))),
            )
            .child(self.close_button(cx))
    }

    /// How wide the picture is for its height.
    pub(super) fn shape(&self) -> Option<f32> {
        self.shape
    }

    /// The bar under the pages. While the film is in its own window, it says
    /// so and has the way back.
    pub fn bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.curtain.moving() {
            window.request_animation_frame();
        }
        let (name, more) = self.words(false);
        let failed = matches!(self.state, State::Failed(..));
        let out = matches!(self.place, Place::Corner(_));
        let skip = self.part().filter(|_| !out).map(|(p, _)| {
            ui::quiet("small-skip", cx)
                .h(px(36.))
                .px(px(14.))
                .flex_shrink_0()
                .label(format!("Skip {}", p.name()))
                .on_click(cx.listener(|this, _, _, _| this.skip_part()))
        });
        let line = div().h(px(3.)).w_full().bg(theme::glass()).child(
            div()
                .h_full()
                .w(relative(self.part_done()))
                .bg(theme::accent()),
        );
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .when(out, |d| {
                d.child(
                    h_flex()
                        .gap_1()
                        .text_size(px(ts::SMALL))
                        .text_color(theme::text_2())
                        .child(ui::icon("picture-in-picture-2").size(px(14.)))
                        .child(div().truncate().child("In the small window")),
                )
            })
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(ts::SMALL))
                    .text_color(match failed {
                        true => theme::bad(),
                        false => theme::text_2(),
                    })
                    .child(more),
            );
        let picture = match out {
            true => {
                let art = self.item().picture(Shape::Backdrop);
                ui::art(&self.pictures, art, cx).bg(theme::panel())
            }
            // Nothing is painted here: the video is under the window.
            false => self.screen(cx),
        };
        let buttons = match out {
            true => h_flex()
                .gap_1()
                .flex_shrink_0()
                .child(
                    ui::quiet("small-back", cx)
                        .h(px(36.))
                        .px(px(14.))
                        .mr_1()
                        .icon(ui::icon("maximize-2").size(px(16.)))
                        .label("Bring it back")
                        .on_click(cx.listener(|this, _, _, cx| this.grow(cx))),
                )
                .child(self.pause_button(cx))
                .child(
                    ui::round("small-in", "panel-bottom", "Show it in this bar", cx)
                        .on_click(cx.listener(|this, _, w, cx| this.shrink(Escape::Bar, w, cx))),
                )
                .child(self.close_button(cx)),
            false => h_flex()
                .gap_3()
                .flex_shrink_0()
                .child(self.small_buttons(cx))
                .child(
                    ui::round(
                        "small-out",
                        "picture-in-picture-2",
                        "Small window in front of everything",
                        cx,
                    )
                    .on_click(cx.listener(|this, _, w, cx| this.shrink(Escape::Corner, w, cx))),
                )
                .child(self.doors(cx)),
        };
        h_flex()
            .h(px(BAR))
            .w_full()
            .flex_shrink_0()
            .child(
                picture
                    .id("small-screen")
                    .relative()
                    .h_full()
                    .w(px((BAR * 16. / 9.).round()))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .tooltip(|w, cx| Tooltip::new("Back to the big player").build(w, cx))
                    .on_click(cx.listener(|this, _, _, cx| this.grow(cx))),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(theme::panel())
                    .child(line)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_h_0()
                            .px_4()
                            .gap_3()
                            .child(words)
                            .children(skip)
                            .child(buttons),
                    ),
            )
    }
}

/// The place for the subtitles, in hundredths of the picture from above.
fn above_controls(tall: Option<f32>) -> i32 {
    match tall {
        Some(t) => (100. - 100. * CONTROLS_HIGH / t.max(1.))
            .round()
            .clamp(40., 100.) as i32,
        None => 100,
    }
}

#[cfg(test)]
mod tests {
    use super::above_controls;

    #[test]
    fn subtitles_stay_just_above_the_controls() {
        assert_eq!(above_controls(None), 100);
        for tall in [135., 180., 260., 400.] {
            let gap = tall * (100 - above_controls(Some(tall))) as f32 / 100.;
            assert!((gap - 62.).abs() < 3., "{gap} of {tall}");
        }
    }
}
