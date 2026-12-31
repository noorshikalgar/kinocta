//! The desktop around a small window: where the mouse is, where the screen
//! ends, and where a window comes to rest. All in the screen's own pixels.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Spot {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn middle(&self) -> (f32, f32) {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }

    /// Another size. The side that is nearer to the edge of the screen stays
    /// where it is.
    pub fn resized(&self, w: f32, h: f32, area: &Spot) -> Spot {
        let (mx, my) = self.middle();
        let (ax, ay) = area.middle();
        Spot {
            x: if mx > ax { self.right() - w } else { self.x },
            y: if my > ay { self.bottom() - h } else { self.y },
            w,
            h,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
}

/// The screen a window is on, without the taskbar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub area: Spot,
    /// No other screen on that side, so a window can hide there.
    pub ends_left: bool,
    pub ends_right: bool,
    /// Screen pixels for one of ours.
    pub scale: f32,
}

/// Between a resting window and the edge.
const GAP: f32 = 16.;
/// So near to the edge, a window goes there by itself.
const NEAR: f32 = 48.;
/// What stays visible of a hidden window.
pub const TAB: f32 = 28.;
/// Faster than this, in pixels a second, it was thrown.
const THROW: f32 = 900.;

/// Where a window that was let go comes to rest, and whether it hides.
/// `v`: how fast it was moving.
pub fn land(s: Spot, v: (f32, f32), room: &Room) -> (Spot, Option<Side>) {
    let (a, k) = (room.area, room.scale);
    let (gap, near) = (GAP * k, NEAR * k);
    let thrown = v.0.hypot(v.1) > THROW * k;
    let sideways = v.0.abs() > v.1.abs() * 2.;
    let hides = |end: bool, over: bool, touching: bool, towards: bool| {
        end && (over || (thrown && sideways && touching && towards))
    };
    let x_side = if hides(
        room.ends_left,
        s.middle().0 < a.x,
        s.x < a.x + near,
        v.0 < 0.,
    ) {
        Some(Side::Left)
    } else if hides(
        room.ends_right,
        s.middle().0 > a.right(),
        s.right() > a.right() - near,
        v.0 > 0.,
    ) {
        Some(Side::Right)
    } else {
        None
    };
    let (low, high) = (a.x + gap, (a.right() - gap - s.w).max(a.x + gap));
    let (top, bottom) = (a.y + gap, (a.bottom() - gap - s.h).max(a.y + gap));
    let rest = |at: f32, low: f32, high: f32| {
        if at < low + near {
            low
        } else if at > high - near {
            high
        } else {
            at
        }
    };
    let (mut x, mut y) = (rest(s.x, low, high), rest(s.y, top, bottom));
    if thrown {
        // Where the hand threw it. Straight up or straight aside it keeps to
        // the half of the screen it is in.
        let goes = |v: f32, other: f32, at: f32, middle: f32| match v.abs() > other.abs() * 0.4 {
            true => v > 0.,
            false => at > middle,
        };
        let ((mx, my), (cx, cy)) = (s.middle(), a.middle());
        x = if goes(v.0, v.1, mx, cx) { high } else { low };
        y = if goes(v.1, v.0, my, cy) { bottom } else { top };
    }
    match x_side {
        Some(Side::Left) => x = a.x - s.w + TAB * k,
        Some(Side::Right) => x = a.right() - TAB * k,
        None => {}
    }
    if x_side.is_some() {
        y = s.y.clamp(top, bottom);
    }
    (Spot { x, y, ..s }, x_side)
}

/// Back on the screen from its hiding place.
pub fn return_from(side: Side, s: Spot, room: &Room) -> Spot {
    let gap = GAP * room.scale;
    let x = match side {
        Side::Left => room.area.x + gap,
        Side::Right => room.area.right() - gap - s.w,
    };
    Spot { x, ..s }
}

/// The first place of all: the lower right corner.
pub fn first(w: f32, h: f32, room: &Room) -> Spot {
    let gap = GAP * room.scale;
    Spot {
        x: room.area.right() - gap - w,
        y: room.area.bottom() - gap - h,
        w,
        h,
    }
}

/// A window on its way: it starts as fast as the hand was, and stops softly.
#[derive(Clone, Copy, Debug)]
pub struct Flight {
    from: Spot,
    v: (f32, f32),
    pub to: Spot,
    since: Instant,
}

impl Flight {
    /// How quickly it settles: about a third of a second.
    const PULL: f32 = 15.;

    pub fn new(from: Spot, v: (f32, f32), to: Spot) -> Self {
        Self {
            from,
            v,
            to,
            since: Instant::now(),
        }
    }

    pub fn now(&self) -> (Spot, bool) {
        self.at(self.since.elapsed())
    }

    /// Where it is, and whether it has arrived.
    fn at(&self, t: Duration) -> (Spot, bool) {
        let t = t.as_secs_f32();
        if t > 0.7 || crate::motion::calm() {
            return (self.to, true);
        }
        let fade = (-Self::PULL * t).exp();
        // A spring that never swings back when it starts at rest.
        let go = |from: f32, to: f32, v: f32| {
            let a = from - to;
            to + (a + (v + Self::PULL * a) * t) * fade
        };
        let (f, to) = (self.from, self.to);
        let s = Spot {
            x: go(f.x, to.x, self.v.0),
            y: go(f.y, to.y, self.v.1),
            w: go(f.w, to.w, 0.),
            h: go(f.h, to.h, 0.),
        };
        (s, false)
    }
}

/// How fast the hand was in the last moment before it let go.
#[derive(Default)]
pub struct Trail(Vec<(Instant, f32, f32)>);

impl Trail {
    const LONG: Duration = Duration::from_millis(80);

    pub fn add(&mut self, now: Instant, (x, y): (f32, f32)) {
        self.0.retain(|p| now.duration_since(p.0) <= Self::LONG);
        self.0.push((now, x, y));
    }

    pub fn speed(&self) -> (f32, f32) {
        let (Some(a), Some(b)) = (self.0.first(), self.0.last()) else {
            return (0., 0.);
        };
        let t = b.0.duration_since(a.0).as_secs_f32();
        if t < 0.01 {
            return (0., 0.);
        }
        let v = |d: f32| (d / t).clamp(-6000., 6000.);
        (v(b.1 - a.1), v(b.2 - a.2))
    }
}

/// For trying it without taking somebody's mouse: a file with "x y down".
#[cfg(all(debug_assertions, any(windows, target_os = "macos")))]
fn pretended() -> Option<((f32, f32), bool)> {
    use std::sync::{LazyLock, Mutex};
    static FILE: LazyLock<Option<String>> = LazyLock::new(|| std::env::var("KINOCTA_HAND").ok());
    static LAST: Mutex<((f32, f32), bool)> = Mutex::new(((0., 0.), false));
    let words = std::fs::read_to_string(FILE.as_ref()?).unwrap_or_default();
    let n: Vec<f32> = words
        .split(' ')
        .filter_map(|w| w.trim().parse().ok())
        .collect();
    let mut last = LAST.lock().unwrap();
    // While the file is being written it can be empty.
    if let [x, y, down] = n[..] {
        *last = ((x, y), down != 0.);
    }
    Some(*last)
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Dwm::*;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    use super::{Room, Spot};

    /// Where the mouse is, and whether its main button is down.
    pub fn hand() -> ((f32, f32), bool) {
        #[cfg(debug_assertions)]
        if let Some(h) = super::pretended() {
            return h;
        }
        let mut p = POINT { x: 0, y: 0 };
        let down = unsafe {
            GetCursorPos(&mut p);
            let button = match GetSystemMetrics(SM_SWAPBUTTON) {
                0 => VK_LBUTTON,
                _ => VK_RBUTTON,
            };
            GetAsyncKeyState(button.into()) < 0
        };
        ((p.x as f32, p.y as f32), down)
    }

    /// Screen pixels for one of ours.
    pub fn scale(window: &gpui_kit::Window) -> f32 {
        window.scale_factor()
    }

    /// Nothing to do: these are for a Mac.
    pub fn ground(_: isize) {}

    pub fn lights(_: isize, _: bool) {}

    fn spot(r: RECT) -> Spot {
        Spot {
            x: r.left as f32,
            y: r.top as f32,
            w: (r.right - r.left) as f32,
            h: (r.bottom - r.top) as f32,
        }
    }

    /// The screen with most of this window, or the nearest one.
    pub fn room(s: &Spot, scale: f32) -> Room {
        let r = RECT {
            left: s.x as i32,
            top: s.y as i32,
            right: s.right() as i32,
            bottom: s.bottom() as i32,
        };
        unsafe {
            let m = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
            let mut i: MONITORINFO = std::mem::zeroed();
            i.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(m, &mut i);
            let middle = (r.top + r.bottom) / 2;
            let y = middle.clamp(i.rcMonitor.top, i.rcMonitor.bottom - 1);
            let ends = |x: i32| MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL).is_null();
            Room {
                area: spot(i.rcWork),
                ends_left: ends(i.rcMonitor.left - 1),
                ends_right: ends(i.rcMonitor.right),
                scale,
            }
        }
    }

    pub fn place_of(window: isize) -> Spot {
        let mut r = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(window as _, &mut r) };
        spot(r)
    }

    /// Never while our own window is being drawn or changed: it answers at
    /// once.
    pub fn put(window: isize, s: Spot) {
        let (x, y) = (s.x.round() as i32, s.y.round() as i32);
        let (w, h) = (s.w.round() as i32, s.h.round() as i32);
        let flags = SWP_NOACTIVATE | SWP_NOZORDER;
        unsafe { SetWindowPos(window as _, std::ptr::null_mut(), x, y, w, h, flags) };
    }

    /// Until the next picture is on the screen.
    pub fn wait_for_screen() {
        let since = std::time::Instant::now();
        unsafe { DwmFlush() };
        // It can come back at once, when the screen is off for example.
        if since.elapsed().as_millis() < 2 {
            std::thread::sleep(std::time::Duration::from_millis(6));
        }
    }

    /// Without taking the keyboard.
    pub fn show(window: isize) {
        unsafe { ShowWindow(window as _, SW_SHOWNOACTIVATE) };
    }

    /// No frame, and round corners where the system has them.
    pub fn undress(window: isize) {
        unsafe {
            let style = GetWindowLongPtrW(window as _, GWL_STYLE) as u32;
            let kept = style & (WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS);
            SetWindowLongPtrW(window as _, GWL_STYLE, (kept | WS_POPUP) as isize);
            let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED;
            SetWindowPos(window as _, std::ptr::null_mut(), 0, 0, 0, 0, flags);
            let round = DWMWCP_ROUND;
            DwmSetWindowAttribute(
                window as _,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&round as *const i32).cast(),
                4,
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[path = "desk/mac.rs"]
mod system;

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    use super::{Room, Spot};

    pub fn scale(window: &gpui_kit::Window) -> f32 {
        window.scale_factor()
    }

    pub fn ground(_: isize) {}

    pub fn lights(_: isize, _: bool) {}

    pub fn hand() -> ((f32, f32), bool) {
        ((0., 0.), false)
    }

    pub fn room(_: &Spot, scale: f32) -> Room {
        Room {
            scale,
            ..Default::default()
        }
    }

    pub fn place_of(_: isize) -> Spot {
        Spot::default()
    }

    pub fn put(_: isize, _: Spot) {}

    pub fn wait_for_screen() {
        std::thread::sleep(std::time::Duration::from_millis(8));
    }

    pub fn show(_: isize) {}

    pub fn undress(_: isize) {}
}

pub use system::*;

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Room = Room {
        area: Spot {
            x: 0.,
            y: 0.,
            w: 1920.,
            h: 1040.,
        },
        ends_left: true,
        ends_right: false,
        scale: 1.,
    };

    fn at(x: f32, y: f32) -> Spot {
        Spot {
            x,
            y,
            w: 400.,
            h: 225.,
        }
    }

    fn lands(s: Spot, v: (f32, f32)) -> (f32, f32, Option<Side>) {
        let (s, side) = land(s, v, &ROOM);
        (s.x, s.y, side)
    }

    #[test]
    fn stays_where_it_is_put() {
        assert_eq!(lands(at(700., 400.), (0., 0.)), (700., 400., None));
        // Near an edge it goes there, over the edge it comes back.
        assert_eq!(lands(at(40., 400.), (0., 0.)), (16., 400., None));
        assert_eq!(lands(at(700., 1000.), (0., 0.)), (700., 799., None));
        assert_eq!(lands(at(1700., -90.), (0., 0.)), (1504., 16., None));
    }

    #[test]
    fn flies_to_the_corner_it_is_thrown_at() {
        let v = (-2500., -1500.);
        assert_eq!(lands(at(700., 400.), v), (16., 16., None));
        // Also when the screen is wide and the throw short.
        assert_eq!(lands(at(16., 16.), (1000., 800.)), (1504., 799., None));
        assert_eq!(lands(at(16., 600.), (-1500., -1100.)), (16., 16., None));
        // A throw straight up stays on its side.
        assert_eq!(lands(at(1200., 700.), (0., -3000.)), (1504., 16., None));
    }

    #[test]
    fn hides_only_where_the_screens_end() {
        let left = Some(Side::Left);
        assert_eq!(lands(at(-250., 300.), (0., 0.)), (-372., 300., left));
        // Thrown at the edge it rests on already.
        assert_eq!(lands(at(16., 300.), (-1500., 0.)), (-372., 300., left));
        // Another screen begins here.
        assert_eq!(lands(at(1800., 300.), (0., 0.)).2, None);
        let back = return_from(Side::Left, at(-372., 300.), &ROOM);
        assert_eq!((back.x, back.y), (16., 300.));
    }

    #[test]
    fn grows_away_from_the_nearer_edges() {
        let s = at(1504., 799.).resized(520., 292., &ROOM.area);
        assert_eq!((s.right(), s.bottom()), (1904., 1024.));
        let s = at(16., 16.).resized(320., 180., &ROOM.area);
        assert_eq!((s.x, s.y), (16., 16.));
    }

    #[test]
    fn flies_on_from_the_hand_and_arrives() {
        let f = Flight::new(at(700., 400.), (-2000., 0.), at(16., 16.));
        let early = f.at(Duration::from_millis(10)).0;
        assert!((early.x - 680.).abs() < 12., "{early:?}");
        let late = f.at(Duration::from_millis(600)).0;
        assert!((late.x - 16.).abs() < 1.5, "{late:?}");
        assert_eq!(f.at(Duration::from_secs(1)), (at(16., 16.), true));
    }

    #[test]
    fn only_the_last_moment_counts_for_a_throw() {
        let (t, mut l) = (Instant::now(), Trail::default());
        for n in 0..20 {
            l.add(t + Duration::from_millis(n * 10), (n as f32 * 30., 0.));
        }
        assert!((l.speed().0 - 3000.).abs() < 1.);
        // It was held still before it was let go.
        for n in 20..32 {
            l.add(t + Duration::from_millis(n * 10), (570., 0.));
        }
        assert_eq!(l.speed(), (0., 0.));
    }
}
