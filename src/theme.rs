//! Every colour and text size in the app.

use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{px, rgb, rgba, transparent_black, App, Rgba};

macro_rules! solid {
    ($($(#[$doc:meta])* $name:ident => $value:literal;)*) => {
        $($(#[$doc])* pub fn $name() -> Rgba { rgb($value) })*
    };
}

solid! {
    /// Window background, behind the artwork.
    canvas => 0x0b0c0e;
    /// The background's lighter top, where artwork will be.
    canvas_top => 0x1a1c21;
    /// Menus and panels that float.
    panel => 0x16181c;
    text => 0xffffff;
    /// Second line of text.
    text_2 => 0xc9ccd1;
    /// The one strong button on a screen.
    accent => 0xffffff;
    accent_hover => 0xdfe1e5;
    on_accent => 0x0b0c0e;
    /// Outline of things to type in: at least 3:1 on the canvas.
    edge => 0x7d828b;
    bad => 0xffa79c;
}

/// Light laid over whatever is behind: buttons and rows.
pub fn glass() -> Rgba {
    rgba(0xffffff1f)
}

pub fn glass_hover() -> Rgba {
    rgba(0xffffff38)
}

/// Text sizes in pixels. Nothing below 12.5.
pub mod size {
    pub const SMALL: f32 = 13.;
    pub const BODY: f32 = 14.;
    pub const SECTION: f32 = 18.;
    pub const TITLE: f32 = 32.;
    pub const CODE: f32 = 44.;
}

pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    // Always there: a bar that hides looks like no bar.
    Theme::set_scrollbar_mode(ScrollbarMode::Always, cx);
    Theme::update(cx, |t| {
        t.radius = px(12.);
        let c = &mut t.colors;
        c.background = canvas().into();
        c.foreground = text().into();
        c.muted_foreground = text_2().into();
        c.popover = panel().into();
        c.popover_foreground = text().into();
        c.border = glass().into();
        c.accent = glass_hover().into();
        c.input = edge().into();
        c.ring = text().into();
        c.caret = text().into();
        c.title_bar = transparent_black();
        c.title_bar_border = transparent_black();
    });
    // The video is under our window: every page paints its own background.
    Theme::global_mut(cx).tokens.background = transparent_black().into();
}
