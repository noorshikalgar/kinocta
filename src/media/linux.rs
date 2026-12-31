//! MPRIS: how the desktops of Linux show what plays and pass on the keys.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};

use zbus::object_server::InterfaceRef;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

use super::{Key, Now};

const PLACE: &str = "/org/mpris/MediaPlayer2";

pub struct Keys {
    pressed: Receiver<Key>,
    /// Asking the desktop can take a moment, so a thread of its own does it.
    news: Sender<Now>,
    now: Option<Now>,
}

impl Keys {
    pub fn new(_: &gpui_kit::Window) -> Option<Self> {
        let (tx, pressed) = channel();
        let (news, heard) = channel();
        std::thread::Builder::new()
            .name("media keys".into())
            .spawn(move || {
                // Without it only these keys do not work.
                if let Err(e) = serve(tx, heard) {
                    crate::debug::say("Media keys", format!("Not on this desktop: {e}"));
                }
            })
            .ok()?;
        Some(Self {
            pressed,
            news,
            now: None,
        })
    }

    pub fn pressed(&self) -> Vec<Key> {
        self.pressed.try_iter().collect()
    }

    /// Tells the system only what changed.
    pub fn tell(&mut self, now: Now) {
        if self.now.as_ref() != Some(&now) {
            let _ = self.news.send(now.clone());
            self.now = Some(now);
        }
    }
}

/// Until `Keys` goes: then the desktop forgets us too.
fn serve(keys: Sender<Key>, news: Receiver<Now>) -> zbus::Result<()> {
    // The first news, so that nobody sees an empty player.
    let Ok(now) = news.recv() else { return Ok(()) };
    let line = zbus::blocking::connection::Builder::session()?
        .serve_at(PLACE, App)?
        .serve_at(PLACE, Player { keys, now })?
        // Another Kinocta may be open: each has a name of its own.
        .name(format!(
            "org.mpris.MediaPlayer2.kinocta.instance{}",
            std::process::id()
        ))?
        .build()?;
    let server = line.inner().object_server();
    let player: InterfaceRef<Player> = zbus::block_on(server.interface(PLACE))?;
    while let Ok(now) = news.recv() {
        zbus::block_on(async {
            let mut p = player.get_mut().await;
            p.now = now;
            let to = player.signal_emitter();
            p.playback_status_changed(to).await?;
            p.metadata_changed(to).await?;
            p.can_go_next_changed(to).await?;
            p.can_go_previous_changed(to).await
        })?;
    }
    Ok(())
}

struct App;

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl App {
    fn raise(&self) {}

    fn quit(&self) {}

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> &str {
        "Kinocta"
    }

    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        "kinocta"
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec![]
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        vec![]
    }
}

struct Player {
    keys: Sender<Key>,
    now: Now,
}

impl Player {
    fn press(&self, k: Key) {
        let _ = self.keys.send(k);
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn play(&self) {
        self.press(Key::Play);
    }

    fn pause(&self) {
        self.press(Key::Pause);
    }

    fn play_pause(&self) {
        self.press(Key::Toggle);
    }

    /// The film stays open: a slip on the keyboard must not lose the place.
    fn stop(&self) {
        self.press(Key::Pause);
    }

    fn next(&self) {
        self.press(Key::Next);
    }

    fn previous(&self) {
        self.press(Key::Previous);
    }

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        match self.now.paused {
            true => "Paused",
            false => "Playing",
        }
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let track = ObjectPath::from_static_str_unchecked("/kinocta/now");
        [
            ("mpris:trackid", Value::from(track)),
            ("xesam:title", Value::from(self.now.title.as_str())),
            ("xesam:artist", Value::from(vec![self.now.more.as_str()])),
        ]
        .into_iter()
        .filter_map(|(k, v)| Some((k.to_owned(), v.try_to_owned().ok()?)))
        .collect()
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        1.
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        0
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.now.next
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.now.previous
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}
