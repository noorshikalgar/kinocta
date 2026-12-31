//! The small window: it stays in front, goes wherever the hand takes it, and
//! can be a picture, a bar, or hidden at the side of the screen.

use std::time::Instant;

use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::small::Place;
use super::{Moved, Player, State};
use crate::desk::{self, Flight, Side, Spot, Trail, TAB};
use crate::mpv::pane;
use crate::settings;
use crate::theme::{self, size as ts};
use crate::ui;

/// How wide the picture can be, and its two usual sizes.
pub const NARROW: f32 = 240.;
const SMALL: f32 = 320.;
const BIG: f32 = 520.;
/// The playing bar.
const PILL: (f32, f32) = (380., 64.);
/// A hand that moves less than this has clicked.
const STILL: f32 = 4.;
/// The part of each corner that changes the size.
const GRIP: f32 = 14.;

pub(super) fn open(player: Entity<Player>, window: &mut Window, cx: &mut App) {
    if !matches!(player.read(cx).place, Place::Corner(None)) {
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(size(px(SMALL), px(180.)), cx)),
        display_id: window.display(cx).map(|d| d.id()),
        kind: WindowKind::PopUp,
        titlebar: None,
        // It takes its place first.
        show: false,
        window_background: crate::BACKGROUND,
        focus: false,
        is_resizable: false,
        is_minimizable: false,
        // It moves smoothly also while another window has the keyboard.
        inactive_frame_interval: None,
        ..Default::default()
    };
    let big = pane::of(window);
    let weak = player.downgrade();
    let made = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| Corner::new(weak, big, window, cx))
    });
    player.update(cx, |p, cx| {
        p.place = match made {
            Ok((w, _)) => Place::Corner(Some(w)),
            // Better a bar than a film nobody can reach.
            Err(_) => Place::Bar,
        };
        cx.emit(Moved);
        cx.notify();
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Grab {
    Move,
    /// The size. The other corner stays: is that one right, and is it below?
    Size(bool, bool),
}

struct Hold {
    grab: Grab,
    hand: (f32, f32),
    start: Spot,
    trail: Trail,
    moved: bool,
}

/// It goes when the player goes.
pub(super) struct Corner {
    player: WeakEntity<Player>,
    window: isize,
    over: bool,
    /// How wide the picture is, in our pixels. Kept while it is a bar.
    wide: f32,
    pill: bool,
    away: Option<Side>,
    /// Of the picture, wide by high.
    shape: f32,
    spot: Spot,
    hold: Option<Hold>,
    flight: Option<Flight>,
    /// A next step is on its way.
    going: bool,
    focus: FocusHandle,
    _watch: Vec<Subscription>,
}

impl Corner {
    fn new(
        player: WeakEntity<Player>,
        big: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = pane::of(window);
        let mut watch = vec![];
        if let Some(p) = player.upgrade() {
            p.update(cx, |p, _| {
                p.stage.host.set(id);
                if let Some(video) = p.stage.pane.get() {
                    pane::adopt(video, id);
                }
                p.stage.now.set(None);
            });
            watch.push(cx.observe_in(&p, window, |this, p, window, cx| {
                this.fit(p.read(cx).shape(), window, cx);
                cx.notify();
            }));
            watch.push(cx.observe_release_in(&p, window, |_, _, w, _| w.remove_window()));
        }
        // Alt+F4 here closes the film. The window goes with it.
        let p = player.clone();
        window.on_window_should_close(cx, move |w, cx| {
            p.update(cx, |p, cx| p.close(w, cx)).is_err()
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let kept = settings::get(cx).small;
        let shape = player.upgrade().and_then(|p| p.read(cx).shape());
        let mut this = Self {
            player,
            window: id,
            over: false,
            wide: kept.wide,
            pill: kept.pill,
            away: None,
            shape: shape.unwrap_or(16. / 9.),
            spot: Spot::default(),
            hold: None,
            flight: None,
            going: false,
            focus,
            _watch: watch,
        };
        let k = desk::scale(window);
        // Where it was the last time, or beside the big window.
        let near = match kept.at {
            Some((x, y)) => Spot {
                x: x as f32,
                y: y as f32,
                w: 1.,
                h: 1.,
            },
            None => desk::place_of(big),
        };
        let room = desk::room(&near, k);
        let (w, h) = this.size(&room.area, k);
        this.spot = match kept.at {
            Some(_) => desk::land(Spot { w, h, ..near }, (0., 0.), &room).0,
            None => desk::first(w, h, &room),
        };
        let spot = this.spot;
        cx.spawn(async move |_, _| {
            desk::undress(id);
            desk::put(id, spot);
            desk::show(id);
        })
        .detach();
        this
    }

    /// In the pixels of the screen.
    fn size(&self, area: &Spot, k: f32) -> (f32, f32) {
        if self.pill {
            return (PILL.0 * k, PILL.1 * k);
        }
        // A tall picture may not fill the screen.
        let most = (area.w * 0.6).min(area.h * 0.7 * self.shape);
        let w = (self.wide * k).clamp(NARROW * k, most.max(NARROW * k));
        (w, w / self.shape)
    }

    /// Another film can have another shape.
    fn fit(&mut self, shape: Option<f32>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = shape.filter(|s| (s - self.shape).abs() > 0.01) {
            self.shape = s;
            if self.hold.is_none() {
                self.reshape(window, cx);
            }
        }
    }

    /// Goes softly to the size it should have now.
    fn reshape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let k = desk::scale(window);
        let from = self.flight.map_or(self.spot, |f| f.to);
        let room = desk::room(&from, k);
        let (w, h) = self.size(&room.area, k);
        let to = from.resized(w, h, &room.area);
        let to = match self.away {
            // Only its tab is on the screen, that stays.
            Some(Side::Left) => Spot {
                x: room.area.x - w + TAB * k,
                ..to
            },
            Some(Side::Right) => Spot { x: from.x, ..to },
            None => desk::land(to, (0., 0.), &room).0,
        };
        self.fly((0., 0.), to, window, cx);
    }

    fn fly(&mut self, v: (f32, f32), to: Spot, window: &mut Window, cx: &mut Context<Self>) {
        self.flight = Some(Flight::new(self.spot, v, to));
        self.go_on(window, cx);
        cx.notify();
    }

    /// The next time it opens the same way.
    fn keep(&self, at: Spot, cx: &mut Context<Self>) {
        let (away, wide, pill) = (self.away.is_some(), self.wide, self.pill);
        settings::change(cx, |s| {
            if !away {
                s.small.at = Some((at.x.round() as i32, at.y.round() as i32));
            }
            (s.small.wide, s.small.pill) = (wide, pill);
        });
    }

    fn take(&mut self, grab: Grab, window: &mut Window, cx: &mut Context<Self>) {
        self.flight = None;
        self.hold = Some(Hold {
            grab,
            hand: desk::hand().0,
            start: self.spot,
            trail: Trail::default(),
            moved: false,
        });
        self.go_on(window, cx);
    }

    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.going, true) {
            return;
        }
        // Its own beat: waiting to be painted comes last in line, and the
        // movement would not be even.
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_spawn(async { desk::wait_for_screen() }).await;
            let Ok((id, spot)) = this.update_in(cx, |this, window, cx| {
                this.step(window, cx);
                (this.window, this.spot)
            }) else {
                return;
            };
            // Only now: the window tells us about it at once, and in there
            // we were busy.
            desk::put(id, spot);
            if !this.read_with(cx, |this, _| this.going).unwrap_or(false) {
                return;
            }
        })
        .detach();
    }

    /// Once for every picture on the screen, as long as something moves.
    fn step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let k = desk::scale(window);
        if let Some(mut hold) = self.hold.take() {
            let (hand, down) = desk::hand();
            hold.trail.add(Instant::now(), hand);
            let (dx, dy) = (hand.0 - hold.hand.0, hand.1 - hold.hand.1);
            hold.moved |= dx.hypot(dy) > STILL * k;
            if hold.moved {
                self.follow(&hold, hand, k);
            }
            if down {
                self.hold = Some(hold);
            } else {
                self.let_go(hold, window, cx);
            }
        } else if let Some(f) = self.flight {
            let (spot, there) = f.now();
            self.spot = spot;
            if there {
                self.flight = None;
                // Not at the start: writing takes time, and it would show.
                self.keep(f.to, cx);
            }
        }
        self.going = self.hold.is_some() || self.flight.is_some();
    }

    fn follow(&mut self, hold: &Hold, hand: (f32, f32), k: f32) {
        let s = hold.start;
        match hold.grab {
            Grab::Move => {
                // On a screen with other pixels it has another size.
                let room = desk::room(&self.spot, k);
                let (w, h) = self.size(&room.area, k);
                let part = ((hold.hand.0 - s.x) / s.w, (hold.hand.1 - s.y) / s.h);
                self.spot = Spot {
                    x: hand.0 - part.0 * w,
                    y: hand.1 - part.1 * h,
                    w,
                    h,
                };
            }
            Grab::Size(right, below) => {
                let dx = (hand.0 - hold.hand.0) * if right { -1. } else { 1. };
                let dy = (hand.1 - hold.hand.1) * if below { -1. } else { 1. };
                // The direction the hand went further.
                let more = match dx.abs() > (dy * self.shape).abs() {
                    true => dx,
                    false => dy * self.shape,
                };
                self.wide = (s.w + more) / k;
                let room = desk::room(&s, k);
                let (w, h) = self.size(&room.area, k);
                self.wide = w / k;
                self.spot = Spot {
                    x: if right { s.right() - w } else { s.x },
                    y: if below { s.bottom() - h } else { s.y },
                    w,
                    h,
                };
            }
        }
    }

    fn let_go(&mut self, hold: Hold, window: &mut Window, cx: &mut Context<Self>) {
        if !hold.moved {
            if self.away.is_some() {
                self.come_back(window, cx);
            }
            return;
        }
        let v = match hold.grab {
            Grab::Move => hold.trail.speed(),
            Grab::Size(..) => (0., 0.),
        };
        let room = desk::room(&self.spot, desk::scale(window));
        let (to, side) = desk::land(self.spot, v, &room);
        self.away = side;
        self.fly(v, to, window, cx);
    }

    fn come_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(side) = self.away.take() {
            let room = desk::room(&self.spot, desk::scale(window));
            let to = desk::return_from(side, self.spot, &room);
            self.fly((0., 0.), to, window, cx);
        }
    }

    /// Small, big, small.
    fn other_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pill {
            return self.set_pill(false, window, cx);
        }
        self.wide = match self.wide < (SMALL + BIG) / 2. {
            true => BIG,
            false => SMALL,
        };
        self.reshape(window, cx);
    }

    fn set_pill(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.pill = on;
        self.reshape(window, cx);
    }

    fn shape_button(&self, cx: &mut Context<Self>) -> Button {
        let (icon, tip) = match self.pill {
            true => ("picture-in-picture-2", "Show the picture"),
            false => ("minus", "Only a small bar"),
        };
        let on = !self.pill;
        ui::round("corner-shape", icon, tip, cx)
            .on_click(cx.listener(move |this, _, w, cx| this.set_pill(on, w, cx)))
    }

    /// The hand can be faster than the window it holds.
    fn shows_buttons(&self) -> bool {
        self.over || self.hold.is_some()
    }

    fn picture(&self, p: &Entity<Player>, cx: &mut Context<Self>) -> Div {
        let shape = self.shape_button(cx);
        let over = self.shows_buttons();
        p.update(cx, |p, cx| {
            let (name, more) = p.words(false);
            // Something to see and to click as long as nothing moves.
            let over = over || p.paused || p.state != State::Playing;
            p.lift(over);
            let top = h_flex()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .p_1()
                .pl_3()
                .pb_4()
                .gap_2()
                .bg(super::shade(180., 0xd9))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(held(h_flex()).gap_1().child(shape).child(p.doors(cx)));
            let bottom = v_flex()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .pt_3()
                .pb_2()
                .items_center()
                .bg(super::shade(0., 0xe6))
                .child(held(p.small_buttons(cx)))
                .child(
                    div()
                        .w_full()
                        .px_3()
                        .truncate()
                        .text_center()
                        .text_size(px(ts::SMALL))
                        .text_color(theme::text_2())
                        .child(more),
                );
            div()
                .absolute()
                .size_full()
                .child(p.screen(cx).absolute().size_full())
                .when(over, |d| d.child(top).child(bottom))
                .child(done(p.part_done()))
        })
    }

    fn bar(&self, p: &Entity<Player>, cx: &mut Context<Self>) -> Div {
        let shape = self.shape_button(cx);
        let wide = (PILL.1 * self.shape).clamp(48., 120.);
        p.update(cx, |p, cx| {
            p.lift(false);
            let (name, more) = p.words(true);
            h_flex()
                .absolute()
                .size_full()
                .child(p.screen(cx).relative().h_full().w(px(wide)).flex_shrink_0())
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .pl_3()
                        .pr_2()
                        .gap_2()
                        .bg(theme::panel())
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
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
                                        .text_color(theme::text_2())
                                        .child(more),
                                ),
                        )
                        .child(
                            held(h_flex())
                                .flex_shrink_0()
                                .child(p.pause_button(cx))
                                .child(shape)
                                .child(p.close_button(cx)),
                        ),
                )
                .child(done(p.part_done()))
        })
    }

    /// What is left on the screen of a hidden window: an arrow back.
    fn tab(&self, side: Side) -> Div {
        let (icon, left) = match side {
            Side::Left => ("chevron-right", false),
            Side::Right => ("chevron-left", true),
        };
        div()
            .absolute()
            .size_full()
            .bg(theme::panel())
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(px(TAB))
                    .map(|d| if left { d.left_0() } else { d.right_0() })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::icon(icon).size(px(20.))),
            )
    }

    fn grips(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        [(false, false), (true, false), (false, true), (true, true)]
            .into_iter()
            .map(|(right, below)| {
                let d = div()
                    .id(("grip", usize::from(right) + 2 * usize::from(below)))
                    .absolute()
                    .size(px(GRIP));
                let d = if right { d.right_0() } else { d.left_0() };
                let d = if below { d.bottom_0() } else { d.top_0() };
                let d = match right == below {
                    true => d.cursor_nwse_resize(),
                    false => d.cursor_nesw_resize(),
                };
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.take(Grab::Size(!right, !below), w, cx);
                    }),
                )
            })
            .collect()
    }
}

/// Buttons: a press on them does not take the window along. They must not
/// `occlude`: then the mouse would not be over the window any more, and the
/// buttons would go away under it.
fn held(buttons: Div) -> Div {
    buttons.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// How far the film is, along the lower edge.
fn done(part: f32) -> Div {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .h(px(3.))
        .w(relative(part))
        .bg(theme::accent())
}

impl Render for Corner {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let film = self.player.upgrade().map(|p| {
            if p.read(cx).curtain.moving() {
                window.request_animation_frame();
            }
            match self.pill {
                true => self.bar(&p, cx),
                false => self.picture(&p, cx),
            }
        });
        let grips = match self.pill || self.away.is_some() {
            true => vec![],
            false => self.grips(cx),
        };
        div()
            .id("corner")
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .text_color(theme::text())
            .text_size(px(ts::BODY))
            .line_height(px(20.))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let _ = this.player.update(cx, |p, cx| p.small_key(e, cx));
            }))
            .on_hover(cx.listener(|this, on: &bool, _, cx| {
                this.over = *on;
                cx.notify();
            }))
            // Held anywhere, it moves.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    if e.click_count == 2 && this.away.is_none() {
                        this.hold = None;
                        this.other_size(w, cx);
                    } else {
                        this.take(Grab::Move, w, cx);
                    }
                }),
            )
            .children(film)
            .children(self.away.map(|s| self.tab(s)))
            .children(grips)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Root;
    use gpui_kit::{point, px, Entity, Modifiers, TestAppContext, VisualTestContext};

    use super::{Corner, Grab};
    use crate::journeys::{signed_in, App};

    fn small_window(app: &mut App) -> (VisualTestContext, Entity<Corner>) {
        app.go("films");
        app.go("second film");
        app.go("play");
        app.go("corner");
        let main = app.cx.update(|w, _| w.window_handle());
        let small = app.cx.windows().into_iter().find(|w| *w != main).unwrap();
        let mut cx = VisualTestContext::from_window(small, &app.cx);
        let corner = cx.update(|w, cx| {
            let view = Root::read(w, cx).view().clone();
            view.downcast::<Corner>().ok().unwrap()
        });
        (cx, corner)
    }

    #[gpui::test]
    fn its_buttons_stay_under_the_mouse(cx: &mut TestAppContext) {
        let (_fake, _dir, mut app) = signed_in(cx);
        let (mut cx, corner) = small_window(&mut app);
        let wide = cx.update(|w, _| w.viewport_size().width);
        let (picture, minus) = (point(px(100.), px(90.)), point(wide - px(112.), px(24.)));
        let none = Modifiers::default();
        cx.simulate_mouse_move(picture, None, none);
        assert!(corner.read_with(&cx, |c, _| c.over));
        cx.simulate_mouse_move(minus, None, none);
        assert!(
            corner.read_with(&cx, |c, _| c.over),
            "it takes the button away"
        );
        cx.simulate_click(minus, none);
        assert!(corner.read_with(&cx, |c, _| c.pill && c.hold.is_none()));
    }

    #[gpui::test]
    fn its_buttons_stay_while_it_is_held(cx: &mut TestAppContext) {
        let (_fake, _dir, mut app) = signed_in(cx);
        let (mut cx, corner) = small_window(&mut app);
        // The hand has run ahead of it.
        corner.update(&mut cx, |c, _| c.over = false);
        assert!(!corner.read_with(&cx, |c, _| c.shows_buttons()));
        corner.update_in(&mut cx, |c, w, cx| c.take(Grab::Size(false, false), w, cx));
        assert!(corner.read_with(&cx, |c, _| c.shows_buttons()));
    }
}
