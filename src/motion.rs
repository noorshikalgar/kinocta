//! Movement: a number that goes smoothly to where it is sent, and can turn
//! round half way.

use std::time::{Duration, Instant};

use gpui_kit::{ease_out_quint, Animation};

/// Something arrives or leaves: a panel, a page, the controls.
pub const QUICK: Duration = Duration::from_millis(200);
/// A whole page arrives.
pub const PAGE: Duration = Duration::from_millis(280);
/// Something travels: a row of cards.
pub const TRAVEL: Duration = Duration::from_millis(380);

/// Whether this person asked the system for less movement.
pub fn calm() -> bool {
    // The tests are about the movement, on every computer.
    if cfg!(test) {
        return false;
    }
    #[cfg(windows)]
    {
        static CALM: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *CALM.get_or_init(|| {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            let mut on: i32 = 1;
            let p = (&mut on as *mut i32).cast();
            unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, p, 0) };
            on == 0
        })
    }
    #[cfg(target_os = "macos")]
    {
        static CALM: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *CALM.get_or_init(crate::desk::calm)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}

/// For `with_animation`: fast at first, soft at the end.
pub fn arrive(long: Duration) -> Animation {
    let long = if calm() {
        Duration::from_millis(1)
    } else {
        long
    };
    Animation::new(long).with_easing(ease_out_quint())
}

#[derive(Clone, Copy, Debug)]
pub struct Motion {
    from: f32,
    to: f32,
    since: Instant,
    long: Duration,
}

impl Motion {
    pub fn at(v: f32) -> Self {
        Self {
            from: v,
            to: v,
            since: Instant::now(),
            long: Duration::ZERO,
        }
    }

    pub fn go(&mut self, to: f32, long: Duration) {
        if self.to != to {
            *self = Self {
                from: self.now(),
                to,
                since: Instant::now(),
                long: if calm() { Duration::ZERO } else { long },
            };
        }
    }

    pub fn now(&self) -> f32 {
        if !self.moving() {
            return self.to;
        }
        let t = self.since.elapsed().as_secs_f32() / self.long.as_secs_f32();
        let left = 1. - t.clamp(0., 1.);
        self.to + (self.from - self.to) * left * left * left
    }

    pub fn to(&self) -> f32 {
        self.to
    }

    pub fn moving(&self) -> bool {
        self.since.elapsed() < self.long
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_round_without_a_jump() {
        let mut m = Motion::at(0.);
        assert_eq!(m.now(), 0.);
        m.go(1., Duration::from_millis(80));
        std::thread::sleep(Duration::from_millis(15));
        let half = m.now();
        m.go(0., Duration::from_millis(80));
        assert!(m.now() <= half + 0.3 && m.now() > 0.);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!((m.now(), m.moving()), (0., false));
    }
}
