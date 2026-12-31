//! The desktop of a Mac. The system counts from the lower left corner of the
//! first screen, in points. Here everything is from the upper left, so what
//! is written for Windows works.

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSColor, NSEvent, NSScreen, NSView, NSWindow, NSWindowButton, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::{Room, Spot};

/// How round the corners of a small window are.
const ROUND: f64 = 12.;

/// The window with this view of ours, as long as it is there.
pub fn find(view: isize) -> Option<(Retained<NSWindow>, Retained<NSView>)> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    app.windows().iter().find_map(|w| {
        let all = w.contentView()?.subviews();
        let own = all.iter().find(|v| Retained::as_ptr(v) as isize == view)?;
        Some((w, own))
    })
}

fn screens() -> Vec<Retained<NSScreen>> {
    MainThreadMarker::new().map_or(vec![], |m| NSScreen::screens(m).to_vec())
}

/// The height of the first screen turns the numbers over.
fn top() -> f64 {
    screens().first().map_or(0., |s| s.frame().size.height)
}

fn spot(r: NSRect, top: f64) -> Spot {
    Spot {
        x: r.origin.x as f32,
        y: (top - r.origin.y - r.size.height) as f32,
        w: r.size.width as f32,
        h: r.size.height as f32,
    }
}

/// Screen numbers for one of our pixels: they are the same here, on every
/// screen.
pub fn scale(_: &gpui_kit::Window) -> f32 {
    1.
}

/// Where the mouse is, and whether its main button is down.
pub fn hand() -> ((f32, f32), bool) {
    #[cfg(debug_assertions)]
    if let Some(h) = super::pretended() {
        return h;
    }
    let p = NSEvent::mouseLocation();
    let down = NSEvent::pressedMouseButtons() & 1 != 0;
    ((p.x as f32, (top() - p.y) as f32), down)
}

/// The screen with most of this window, or the nearest one.
pub fn room(s: &Spot, scale: f32) -> Room {
    let (top, all) = (top(), screens());
    let near = |a: &Spot| {
        let w = s.right().min(a.right()) - s.x.max(a.x);
        let h = s.bottom().min(a.bottom()) - s.y.max(a.y);
        match w > 0. && h > 0. {
            true => w * h,
            // Not on it: the gap between them, as a loss.
            false => -w.min(0.).hypot(h.min(0.)),
        }
    };
    let whole: Vec<Spot> = all.iter().map(|s| spot(s.frame(), top)).collect();
    let best = (0..whole.len()).max_by(|a, b| near(&whole[*a]).total_cmp(&near(&whole[*b])));
    let Some(n) = best else {
        return Room {
            scale,
            ..Default::default()
        };
    };
    let me = whole[n];
    let y = s.middle().1.clamp(me.y, me.bottom() - 1.);
    let ends = |x: f32| {
        !whole
            .iter()
            .any(|o| x >= o.x && x < o.right() && y >= o.y && y < o.bottom())
    };
    Room {
        area: spot(all[n].visibleFrame(), top),
        ends_left: ends(me.x - 1.),
        ends_right: ends(me.right()),
        scale,
    }
}

pub fn place_of(window: isize) -> Spot {
    find(window).map_or(Spot::default(), |(w, _)| spot(w.frame(), top()))
}

/// Never while our own window is being drawn or changed: it answers at once.
pub fn put(window: isize, s: Spot) {
    if let Some((w, _)) = find(window) {
        let (x, y) = (s.x.round() as f64, s.y.round() as f64);
        let (wide, high) = (s.w.round() as f64, s.h.round() as f64);
        let at = NSPoint::new(x, top() - y - high);
        w.setFrame_display(NSRect::new(at, NSSize::new(wide, high)), true);
    }
}

/// About one picture on a fast screen.
pub fn wait_for_screen() {
    std::thread::sleep(std::time::Duration::from_millis(8));
}

/// Without taking the keyboard.
pub fn show(window: isize) {
    if let Some((w, _)) = find(window) {
        w.orderFrontRegardless();
    }
}

/// No frame, and round corners.
pub fn undress(window: isize) {
    let Some((w, _)) = find(window) else { return };
    w.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
    w.setHasShadow(true);
    if let Some(all) = w.contentView() {
        all.setWantsLayer(true);
        if let Some(l) = all.layer() {
            l.setCornerRadius(ROUND);
            l.setMasksToBounds(true);
            l.setBackgroundColor(Some(&NSColor::blackColor().CGColor()));
        }
    }
}

/// Black where we draw nothing. The interface is see-through for the video
/// under it, and the desktop must not show.
pub fn ground(window: isize) {
    if let Some((w, _)) = find(window) {
        w.setBackgroundColor(Some(&NSColor::blackColor()));
    }
}

/// The three buttons of the window leave together with the controls of the
/// player. In full screen the system has them.
pub fn lights(window: isize, on: bool) {
    let Some((w, _)) = find(window) else { return };
    let on = on || w.styleMask().contains(NSWindowStyleMask::FullScreen);
    for b in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(b) = w.standardWindowButton(b).filter(|b| b.isHidden() == on) {
            b.setHidden(!on);
        }
    }
}

/// Whether this person asked for less movement.
pub fn calm() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}
