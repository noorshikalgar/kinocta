//! The desktop on Linux, always as X11: only there may a window say where it
//! goes and stay in front. Wayland desktops bring X11 for programs like that.

use std::sync::LazyLock;

use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureWindowAux, ConnectionExt as _, KeyButMask, StackMode, Window,
};
use x11rb::rust_connection::RustConnection;

use super::{Room, Spot};

/// A line of our own to the desktop, and its whole ground.
static DESKTOP: LazyLock<Option<(RustConnection, Window)>> = LazyLock::new(|| {
    let (c, n) = x11rb::connect(None).ok()?;
    let root = c.setup().roots.get(n)?.root;
    // It answers nothing else before this question.
    let _ = c.xfixes_query_version(5, 0).ok()?.reply();
    Some((c, root))
});

/// Before the interface starts: it would choose Wayland.
pub fn prefer_x11() {
    if std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()) && DESKTOP.is_some() {
        std::env::remove_var("WAYLAND_DISPLAY");
    }
}

/// Screen pixels for one of ours.
pub fn scale(window: &gpui_kit::Window) -> f32 {
    window.scale_factor()
}

/// Nothing to do: these are for a Mac.
pub fn ground(_: isize) {}

pub fn lights(_: isize, _: bool) {}

/// Where the mouse is, and whether its main button is down.
pub fn hand() -> ((f32, f32), bool) {
    #[cfg(debug_assertions)]
    if let Some(h) = super::pretended() {
        return h;
    }
    let ask = || {
        let (c, root) = DESKTOP.as_ref()?;
        let p = c.query_pointer(*root).ok()?.reply().ok()?;
        let down = p.mask.contains(KeyButMask::BUTTON1);
        Some(((p.root_x as f32, p.root_y as f32), down))
    };
    ask().unwrap_or_default()
}

fn screens() -> Option<Vec<Spot>> {
    let (c, root) = DESKTOP.as_ref()?;
    let all = c.randr_get_monitors(*root, true).ok()?.reply().ok()?;
    let all = all.monitors.iter().map(|m| Spot {
        x: m.x as f32,
        y: m.y as f32,
        w: m.width as f32,
        h: m.height as f32,
    });
    Some(all.collect())
}

/// Without the panels of the desktop, all screens together.
fn free() -> Option<Spot> {
    let (c, root) = DESKTOP.as_ref()?;
    let read = |name: &[u8]| -> Option<Vec<u32>> {
        let atom = c.intern_atom(true, name).ok()?.reply().ok()?.atom;
        let p = c.get_property(false, *root, atom, AtomEnum::CARDINAL, 0, 1024);
        Some(p.ok()?.reply().ok()?.value32()?.collect())
    };
    let desk = read(b"_NET_CURRENT_DESKTOP").and_then(|v| v.first().copied());
    let areas = read(b"_NET_WORKAREA")?;
    let at = desk.unwrap_or(0) as usize * 4;
    let [x, y, w, h] = *areas.get(at..at + 4)? else {
        return None;
    };
    Some(Spot {
        x: x as f32,
        y: y as f32,
        w: w as f32,
        h: h as f32,
    })
}

fn shared(a: &Spot, b: &Spot) -> Spot {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Spot {
        x,
        y,
        w: a.right().min(b.right()) - x,
        h: a.bottom().min(b.bottom()) - y,
    }
}

/// The screen with most of this window, or the nearest one.
pub fn room(s: &Spot, scale: f32) -> Room {
    let all = screens().unwrap_or_default();
    let near = |a: &Spot| {
        let o = shared(s, a);
        match o.w > 0. && o.h > 0. {
            true => o.w * o.h,
            // Not on it: the gap between them, as a loss.
            false => -o.w.min(0.).hypot(o.h.min(0.)),
        }
    };
    let Some(me) = all.iter().max_by(|a, b| near(a).total_cmp(&near(b))) else {
        return Room {
            scale,
            ..Default::default()
        };
    };
    let y = s.middle().1.clamp(me.y, me.bottom() - 1.);
    let ends = |x: f32| {
        !all.iter()
            .any(|o| x >= o.x && x < o.right() && y >= o.y && y < o.bottom())
    };
    let area = free().map(|f| shared(me, &f));
    Room {
        // Some desktops tell nonsense with more than one screen.
        area: area
            .filter(|a| a.w > me.w / 2. && a.h > me.h / 2.)
            .unwrap_or(*me),
        ends_left: ends(me.x - 1.),
        ends_right: ends(me.right()),
        scale,
    }
}

pub fn place_of(window: isize) -> Spot {
    let ask = || {
        let (c, root) = DESKTOP.as_ref()?;
        let id = window as Window;
        let size = c.get_geometry(id).ok()?.reply().ok()?;
        let at = c.translate_coordinates(id, *root, 0, 0);
        let at = at.ok()?.reply().ok()?;
        Some(Spot {
            x: at.dst_x as f32,
            y: at.dst_y as f32,
            w: size.width as f32,
            h: size.height as f32,
        })
    };
    ask().unwrap_or_default()
}

fn change(window: isize, how: ConfigureWindowAux) {
    if let (Some((c, _)), true) = (DESKTOP.as_ref(), window != 0) {
        let _ = c.configure_window(window as Window, &how);
        let _ = c.flush();
    }
}

pub fn put(window: isize, s: Spot) {
    let how = ConfigureWindowAux::new()
        .x(s.x.round() as i32)
        .y(s.y.round() as i32)
        .width(s.w.round().max(1.) as u32)
        .height(s.h.round().max(1.) as u32);
    change(window, how);
}

/// The mouse pointer, only over this window.
pub fn pointer(window: isize, on: bool) {
    if let (Some((c, _)), true) = (DESKTOP.as_ref(), window != 0) {
        let _ = match on {
            true => c.xfixes_show_cursor(window as Window),
            false => c.xfixes_hide_cursor(window as Window),
        };
        let _ = c.flush();
    }
}

/// About one picture on a fast screen.
pub fn wait_for_screen() {
    std::thread::sleep(std::time::Duration::from_millis(8));
}

/// Without taking the keyboard.
pub fn show(window: isize) {
    if let (Some((c, _)), true) = (DESKTOP.as_ref(), window != 0) {
        let _ = c.map_window(window as Window);
    }
    change(
        window,
        ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
    );
}

/// It never had a frame.
pub fn undress(_: isize) {}
