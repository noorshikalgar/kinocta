//! The debug console: comes down from the top over any page, so the skip
//! button and the controls of the player stay in sight.

use std::time::Duration;

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::debug::{self, Check, Got, Line};
use crate::motion::{Motion, QUICK};
use crate::theme::{self, size as ts};
use crate::ui;

/// Opens and closes the console on every page.
pub const KEY: &str = "f12";

const LOOK: Duration = Duration::from_millis(250);
const ROW: f32 = 24.;

pub struct Console {
    slide: Motion,
    lines: Vec<Line>,
    playing: Option<(String, Vec<Check>)>,
    /// How many changes there were when `lines` was read.
    seen: u64,
    only_bad: bool,
    copied: bool,
    /// The version of the server.
    server: Option<String>,
    list: UniformListScrollHandle,
    checks: ScrollHandle,
    look: Task<()>,
}

impl Console {
    pub fn new() -> Self {
        Self {
            slide: Motion::at(0.),
            lines: vec![],
            playing: None,
            seen: 0,
            only_bad: false,
            copied: false,
            server: None,
            list: UniformListScrollHandle::new(),
            checks: ScrollHandle::new(),
            look: Task::ready(()),
        }
    }

    fn is_open(&self) -> bool {
        self.slide.to() > 0.
    }

    pub fn toggle(&mut self, server: Option<String>, cx: &mut Context<Self>) {
        self.server = server;
        self.set(!self.is_open() && debug::on(), cx);
    }

    fn set(&mut self, open: bool, cx: &mut Context<Self>) {
        self.slide.go(if open { 1. } else { 0. }, QUICK);
        self.look = Task::ready(());
        if open {
            self.read(true);
            self.look = cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(LOOK).await;
                let r = this.update(cx, |this, cx| {
                    if !debug::on() {
                        this.slide.go(0., QUICK);
                        cx.notify();
                    } else if this.seen != debug::changes() {
                        this.read(this.at_the_end());
                        cx.notify();
                    }
                    this.is_open()
                });
                if !r.unwrap_or(false) {
                    return;
                }
            });
        }
        cx.notify();
    }

    /// `follow`: keep the newest line in sight.
    fn read(&mut self, follow: bool) {
        self.seen = debug::changes();
        self.lines = debug::lines();
        self.lines.retain(|l| l.bad || !self.only_bad);
        self.playing = debug::playing();
        self.copied = false;
        if follow && !self.lines.is_empty() {
            let last = self.lines.len() - 1;
            self.list.scroll_to_item(last, ScrollStrategy::Top);
        }
    }

    /// Somebody who scrolled up to read is left alone.
    fn at_the_end(&self) -> bool {
        let base = &self.list.0.borrow().base_handle;
        -base.offset().y >= base.max_offset().y - px(ROW)
    }

    /// The console in words, for the journey tests.
    #[cfg(test)]
    pub fn describe(&self) -> String {
        match self.is_open() {
            true => debug::text(self.server.as_deref()),
            false => "closed".into(),
        }
    }

    fn head(&self, cx: &mut Context<Self>) -> Div {
        let small = |id: &'static str, icon: &str, words: &'static str, cx: &App| {
            ui::quiet(id, cx)
                .h(px(32.))
                .px(px(12.))
                .icon(ui::icon(icon))
                .label(words)
        };
        let only = ui::chip("only-bad", "Only problems", self.only_bad, cx)
            .h(px(32.))
            .on_click(cx.listener(|this, _, _, cx| {
                this.only_bad = !this.only_bad;
                this.read(true);
                cx.notify();
            }));
        let (sign, words) = match self.copied {
            true => ("check", "Copied"),
            false => ("copy", "Copy all"),
        };
        let copy = small("copy-log", sign, words, cx)
            .w(px(112.))
            .tooltip("No names, titles, addresses or keys are in it")
            .on_click(cx.listener(|this, _, _, cx| {
                let all = debug::text(this.server.as_deref());
                cx.write_to_clipboard(ClipboardItem::new_string(all));
                this.copied = true;
                cx.notify();
            }));
        let clear =
            small("clear-log", "trash", "Clear", cx).on_click(cx.listener(|this, _, _, cx| {
                debug::clear();
                this.read(true);
                cx.notify();
            }));
        let close = ui::round("close-console", "x", "Close (F12)", cx)
            .on_click(cx.listener(|this, _, _, cx| this.set(false, cx)));
        h_flex()
            .flex_shrink_0()
            .h(px(52.))
            .pl_4()
            .pr_2()
            .gap_2()
            .border_b_1()
            .border_color(theme::glass())
            .child(ui::icon("terminal").size(px(18.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Debug console"),
            )
            .child(only)
            .child(copy)
            .child(clear)
            .child(close)
    }

    /// What the server gave for the film or episode that is playing.
    fn found(&self) -> impl IntoElement {
        let body = match &self.playing {
            None => v_flex()
                .text_color(theme::text_2())
                .child("Nothing is playing. Start something to see what your server has for it."),
            Some((what, checks)) => v_flex()
                .gap_2()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("Playing: {what}")),
                )
                .children(checks.iter().map(|c| {
                    let (sign, color) = match c.got {
                        Got::Yes => ("check", theme::text()),
                        Got::No => ("minus", theme::text_2()),
                        Got::Bad => ("circle-alert", theme::bad()),
                    };
                    let words = match c.got {
                        Got::Bad => theme::bad(),
                        _ => theme::text_2(),
                    };
                    h_flex()
                        .items_start()
                        .gap_2()
                        .child(
                            div()
                                .pt(px(2.))
                                .text_color(color)
                                .child(ui::icon(sign).size(px(16.))),
                        )
                        .child(div().w(px(96.)).flex_shrink_0().child(c.what))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(words)
                                .child(c.words.clone()),
                        )
                })),
        };
        div()
            .relative()
            .w(relative(0.4))
            .flex_shrink_0()
            .h_full()
            .border_r_1()
            .border_color(theme::glass())
            .child(
                div()
                    .id("found")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.checks)
                    .p_4()
                    .child(body),
            )
            .vertical_scrollbar(&self.checks)
    }

    fn log(&self, cx: &mut Context<Self>) -> AnyElement {
        let room = div().relative().flex_1().min_w_0().h_full().py_2();
        if self.lines.is_empty() {
            let words = match self.only_bad {
                true => "No problems so far.",
                false => "Nothing yet. What the app does next is written here.",
            };
            return room
                .px_4()
                .text_color(theme::text_2())
                .child(div().py_2().child(words))
                .into_any_element();
        }
        let list = uniform_list(
            "log",
            self.lines.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, _| {
                range
                    .map(|i| {
                        let l = &this.lines[i];
                        let words = SharedString::from(l.words.clone());
                        let tip = words.clone();
                        let aside = |wide: f32| {
                            div()
                                .w(px(wide))
                                .flex_shrink_0()
                                .text_color(theme::text_2())
                        };
                        h_flex()
                            .id(i)
                            .w_full()
                            .h(px(ROW))
                            .pl_4()
                            .pr_5()
                            .gap_3()
                            .text_size(px(ts::SMALL))
                            .hover(|s| s.bg(theme::glass()))
                            .child(aside(64.).child(debug::time(l.at)))
                            .child(aside(48.).child(l.from))
                            .when(l.bad, |d| {
                                d.text_color(theme::bad())
                                    .child(ui::icon("circle-alert").size(px(14.)))
                            })
                            .child(div().flex_1().min_w_0().truncate().child(words))
                            // A narrow window cuts long lines.
                            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.list)
        .size_full();
        room.child(list)
            .vertical_scrollbar(&self.list)
            .into_any_element()
    }
}

impl Render for Console {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.slide.moving() {
            window.request_animation_frame();
        }
        let v = self.slide.now();
        if v <= 0. {
            return div();
        }
        let all: f32 = window.viewport_size().height.into();
        let tall = (all * 0.44).clamp(240., 420.);
        let body = h_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_start()
            .child(self.found())
            .child(self.log(cx));
        let card = v_flex()
            .id("console")
            .occlude()
            .w_full()
            .h(px(tall))
            .overflow_hidden()
            .opacity(v)
            .bg(theme::panel())
            .border_1()
            .border_color(theme::glass_hover())
            .rounded(px(12.))
            .shadow_lg()
            .child(self.head(cx))
            .child(body);
        // Below the title bar: the window can still be moved and closed.
        div()
            .absolute()
            .top(px(36. - 16. * (1. - v)))
            .left_0()
            .w_full()
            .px_3()
            .child(card)
    }
}
