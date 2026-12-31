//! The keyboard's own play, next and previous keys. The system hands them to
//! the player that was used last, also when its window is not in front.

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(test, allow(dead_code))]
pub enum Key {
    Play,
    Pause,
    /// One key for both, on a Mac and on Linux.
    #[cfg_attr(windows, allow(dead_code))]
    Toggle,
    Next,
    Previous,
}

/// What the system may show beside its volume control, and which keys work.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub title: String,
    pub more: String,
    pub paused: bool,
    pub next: bool,
    pub previous: bool,
}

#[cfg(all(windows, not(test)))]
mod system {
    use std::sync::mpsc::{channel, Receiver};

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::core::{factory, Result, HSTRING};
    use windows::Foundation::TypedEventHandler;
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls as Controls,
        SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
    };
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop as Interop;

    use super::{Key, Now};

    pub struct Keys {
        controls: Controls,
        token: i64,
        pressed: Receiver<Key>,
        now: Now,
    }

    impl Keys {
        /// `None` where the system has no such thing.
        pub fn new(window: &gpui_kit::Window) -> Option<Self> {
            let RawWindowHandle::Win32(h) = HasWindowHandle::window_handle(window).ok()?.as_raw()
            else {
                return None;
            };
            Self::of(HWND(h.hwnd.get() as _)).ok()
        }

        fn of(window: HWND) -> Result<Self> {
            let controls: Controls =
                unsafe { factory::<Controls, Interop>()?.GetForWindow(window) }?;
            let (tx, pressed) = channel();
            let token = controls.ButtonPressed(&TypedEventHandler::<Controls, Pressed>::new(
                move |_, e| {
                    let key = match e.ok()?.Button()? {
                        Button::Play => Key::Play,
                        Button::Pause => Key::Pause,
                        Button::Next => Key::Next,
                        Button::Previous => Key::Previous,
                        _ => return Ok(()),
                    };
                    let _ = tx.send(key);
                    Ok(())
                },
            ))?;
            controls.SetIsPlayEnabled(true)?;
            controls.SetIsPauseEnabled(true)?;
            controls.SetIsEnabled(true)?;
            Ok(Self {
                controls,
                token,
                pressed,
                now: Now::default(),
            })
        }

        pub fn pressed(&self) -> Vec<Key> {
            self.pressed.try_iter().collect()
        }

        /// Tells the system only what changed.
        pub fn tell(&mut self, now: Now) {
            if now != self.now {
                let _ = self.say(&now);
                self.now = now;
            }
        }

        fn say(&self, now: &Now) -> Result<()> {
            let c = &self.controls;
            c.SetIsNextEnabled(now.next)?;
            c.SetIsPreviousEnabled(now.previous)?;
            c.SetPlaybackStatus(match now.paused {
                true => MediaPlaybackStatus::Paused,
                false => MediaPlaybackStatus::Playing,
            })?;
            let words = c.DisplayUpdater()?;
            words.SetType(MediaPlaybackType::Video)?;
            let video = words.VideoProperties()?;
            video.SetTitle(&HSTRING::from(&now.title))?;
            video.SetSubtitle(&HSTRING::from(&now.more))?;
            words.Update()
        }
    }

    impl Drop for Keys {
        fn drop(&mut self) {
            let _ = self.controls.RemoveButtonPressed(self.token);
            let _ = self.controls.SetPlaybackStatus(MediaPlaybackStatus::Closed);
            let _ = self.controls.SetIsEnabled(false);
        }
    }
}

#[cfg(all(target_os = "macos", not(test)))]
#[path = "media/mac.rs"]
mod system;

#[cfg(all(target_os = "linux", not(test)))]
#[path = "media/linux.rs"]
mod system;

pub use system::Keys;

/// The tests leave the keys of this computer alone.
#[cfg(test)]
mod system {
    use super::{Key, Now};

    pub struct Keys;

    impl Keys {
        pub fn new(_: &gpui_kit::Window) -> Option<Self> {
            None
        }

        pub fn pressed(&self) -> Vec<Key> {
            vec![]
        }

        pub fn tell(&mut self, _: Now) {}
    }
}
