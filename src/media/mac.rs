//! The Mac's own place for this: Control Centre, the keys, and headphones.

use std::ptr::NonNull;
use std::sync::mpsc::{channel, Receiver};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSMutableDictionary, NSNumber, NSString};
use objc2_media_player::*;

use super::{Key, Now};

pub struct Keys {
    centre: Retained<MPRemoteCommandCenter>,
    held: Vec<(Retained<MPRemoteCommand>, Retained<AnyObject>)>,
    pressed: Receiver<Key>,
    now: Option<Now>,
}

/// One key can play and pause. The player turns it into one of the two.
impl Keys {
    pub fn new(_: &gpui_kit::Window) -> Option<Self> {
        let (tx, pressed) = channel();
        unsafe {
            let c = MPRemoteCommandCenter::sharedCommandCenter();
            let held = [
                (c.playCommand(), Key::Play),
                (c.pauseCommand(), Key::Pause),
                (c.togglePlayPauseCommand(), Key::Toggle),
                (c.nextTrackCommand(), Key::Next),
                (c.previousTrackCommand(), Key::Previous),
            ]
            .into_iter()
            .map(|(command, key)| {
                let tx = tx.clone();
                let done = RcBlock::new(move |_: NonNull<MPRemoteCommandEvent>| {
                    let _ = tx.send(key);
                    MPRemoteCommandHandlerStatus::Success
                });
                command.setEnabled(true);
                let token = command.addTargetWithHandler(&done);
                (command, token)
            })
            .collect();
            Some(Self {
                centre: c,
                held,
                pressed,
                now: None,
            })
        }
    }

    pub fn pressed(&self) -> Vec<Key> {
        self.pressed.try_iter().collect()
    }

    /// Tells the system only what changed.
    pub fn tell(&mut self, now: Now) {
        if self.now.as_ref() == Some(&now) {
            return;
        }
        unsafe {
            self.centre.nextTrackCommand().setEnabled(now.next);
            self.centre.previousTrackCommand().setEnabled(now.previous);
            let words = NSMutableDictionary::<NSString, AnyObject>::new();
            words.insert(MPMediaItemPropertyTitle, &NSString::from_str(&now.title));
            words.insert(MPMediaItemPropertyArtist, &NSString::from_str(&now.more));
            let speed = NSNumber::new_f64(if now.paused { 0. } else { 1. });
            words.insert(MPNowPlayingInfoPropertyPlaybackRate, &speed);
            let info = MPNowPlayingInfoCenter::defaultCenter();
            info.setNowPlayingInfo(Some(&words));
            info.setPlaybackState(match now.paused {
                true => MPNowPlayingPlaybackState::Paused,
                false => MPNowPlayingPlaybackState::Playing,
            });
        }
        self.now = Some(now);
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        unsafe {
            for (command, token) in &self.held {
                command.removeTarget(Some(token));
            }
            let info = MPNowPlayingInfoCenter::defaultCenter();
            info.setNowPlayingInfo(None);
            info.setPlaybackState(MPNowPlayingPlaybackState::Stopped);
        }
    }
}
