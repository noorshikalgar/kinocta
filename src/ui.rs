//! The few shared pieces every screen is made of.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonRounded, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::motion;
use crate::pictures::Pictures;
use crate::theme::{self, size as ts};

/// How long a picture takes to appear once it is here.
const FADE: Duration = Duration::from_millis(300);

/// A Lucide icon (https://lucide.dev, ISC licence) in the current text colour.
pub fn icon(name: &str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}

fn pill(id: impl Into<ElementId>, bg: Rgba, hover: Rgba, text: Rgba, cx: &App) -> Button {
    // The kit draws a custom colour at 20 % at rest, so the real background
    // is set on the element.
    let look = ButtonCustomVariant::new(cx)
        .foreground(text.into())
        .hover(hover.into())
        .active(hover.into());
    Button::new(id)
        .custom(look)
        .rounded(ButtonRounded::Size(px(22.)))
        .h(px(44.))
        .px(px(20.))
        .text_size(px(ts::BODY))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .bg(bg)
}

/// The one thing to do next. At most one on a screen.
pub fn primary(id: impl Into<ElementId>, cx: &App) -> Button {
    pill(
        id,
        theme::accent(),
        theme::accent_hover(),
        theme::on_accent(),
        cx,
    )
}

pub fn quiet(id: impl Into<ElementId>, cx: &App) -> Button {
    pill(id, theme::glass(), theme::glass_hover(), theme::text(), cx)
}

/// One line of state: icon, words, colour.
pub fn line(icon_name: &str, color: Rgba, words: impl Into<SharedString>) -> Div {
    h_flex()
        .gap_2()
        .items_start()
        .text_color(color)
        .child(div().pt(px(2.)).child(icon(icon_name).size(px(16.))))
        .child(div().flex_1().min_w_0().child(words.into()))
}

/// A drawing in its own colours. It is made at the size it is shown at: a
/// bigger one made smaller has rough edges.
pub fn drawing(svg: &'static str, wide: f32, tall: f32) -> Img {
    type Made = Mutex<HashMap<(usize, u32, u32), Arc<Image>>>;
    static MADE: LazyLock<Made> = LazyLock::new(Mutex::default);
    let key = (svg.as_ptr() as usize, wide.to_bits(), tall.to_bits());
    let picture = MADE
        .lock()
        .unwrap()
        .entry(key)
        .or_insert_with(|| {
            let sized = svg.replacen(
                "<svg",
                &format!("<svg width=\"{wide}\" height=\"{tall}\""),
                1,
            );
            Arc::new(Image::from_bytes(ImageFormat::Svg, sized.into_bytes()))
        })
        .clone();
    img(picture).w(px(wide)).h(px(tall)).flex_shrink_0()
}

pub fn title(words: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(ts::TITLE))
        .line_height(px(40.))
        .font_weight(FontWeight::BOLD)
        .child(words.into())
}

/// A round button with only an icon. Always says what it does.
pub fn round(id: impl Into<ElementId>, icon_name: &str, tip: &str, cx: &App) -> Button {
    let clear = rgba(0xffffff00);
    let look = ButtonCustomVariant::new(cx)
        .foreground(theme::text().into())
        .hover(theme::glass_hover().into())
        .active(theme::glass_hover().into());
    Button::new(id)
        .custom(look)
        .rounded(ButtonRounded::Size(px(20.)))
        .size(px(40.))
        .bg(clear)
        .cursor_pointer()
        .icon(icon(icon_name).size(px(20.)))
        .tooltip(tip.to_owned())
}

/// A small choice in a row of choices: season, page.
pub fn chip(
    id: impl Into<ElementId>,
    words: impl Into<SharedString>,
    on: bool,
    cx: &App,
) -> Button {
    let (bg, hover, text) = match on {
        true => (theme::accent(), theme::accent_hover(), theme::on_accent()),
        false => (rgba(0xffffff00), theme::glass_hover(), theme::text()),
    };
    pill(id, bg, hover, text, cx)
        .h(px(36.))
        .px(px(14.))
        .flex_shrink_0()
        .label(words.into())
}

/// A picture that fills its box. The box has its size before the picture is
/// there, so nothing moves when it arrives.
pub fn art(pictures: &Entity<Pictures>, path: Option<String>, cx: &mut App) -> Div {
    let none = path.is_none();
    let picture = path
        .as_ref()
        .and_then(|p| pictures.update(cx, |l, _| l.get(p)));
    div()
        .relative()
        .overflow_hidden()
        .bg(theme::glass())
        .when(none, |d| {
            d.flex()
                .items_center()
                .justify_center()
                .text_color(theme::text_2())
                .child(icon("clapperboard").size(px(32.)))
        })
        .when_some(picture, |d, (p, since)| {
            let p = img(p)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
                .rounded(px(8.));
            // It fades in when it comes, not each time it is scrolled into view.
            match since.elapsed() < FADE {
                false => d.child(p),
                true => d.child(p.with_animation(
                    SharedString::from(path.unwrap_or_default()),
                    motion::arrive(FADE),
                    |p, t| p.opacity(t),
                )),
            }
        })
}

/// A card that floats over the page or the picture. `v`: how far it is there.
pub fn floating(id: &'static str, v: f32) -> Stateful<Div> {
    v_flex()
        .id(id)
        .absolute()
        .occlude()
        .overflow_hidden()
        .opacity(v)
        .rounded(px(16.))
        .bg(rgba(0x16181cf2))
        .border_1()
        .border_color(theme::glass())
        .shadow_lg()
}

/// How far somebody got: a line at the bottom of a picture.
pub fn progress(part: f32) -> Div {
    div()
        .absolute()
        .bottom(px(6.))
        .left(px(8.))
        .right(px(8.))
        .h(px(4.))
        .rounded(px(2.))
        .bg(rgba(0x000000b0))
        .child(
            div()
                .h_full()
                .rounded(px(2.))
                .w(relative(part))
                .bg(theme::accent()),
        )
}

/// 1:02:03, or 4:05.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// "1 h 42 min"
pub fn length(seconds: f64) -> String {
    let m = (seconds / 60.).round().max(1.) as u64;
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// A person without a photo.
pub fn face() -> Div {
    div()
        .bg(theme::glass())
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme::text_2())
        .child(icon("user-round").size(px(32.)))
}
