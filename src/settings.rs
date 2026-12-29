//! What a person chose once for everything they watch on this computer.

use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};

use crate::lang::{self, Languages};
use crate::library::QUALITIES;
use crate::session::Store;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// A place in `QUALITIES`.
    pub quality: usize,
    /// In percent.
    pub subtitle_size: i32,
    pub languages: Languages,
    pub play_next: bool,
    pub skip_intros: bool,
    pub skip_recaps: bool,
    pub check_updates: bool,
    /// The debug console can be opened.
    pub console: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quality: 0,
            subtitle_size: 100,
            languages: Languages::default(),
            play_next: true,
            skip_intros: false,
            skip_recaps: false,
            check_updates: false,
            console: false,
        }
    }
}

impl Settings {
    /// A file can be old, or changed by hand.
    pub fn sound(mut self) -> Self {
        if self.quality >= QUALITIES.len() {
            self.quality = 0;
        }
        self.subtitle_size = self.subtitle_size.clamp(50, 200);
        for l in [&mut self.languages.audio, &mut self.languages.subtitles] {
            let mut kept: Vec<String> = vec![];
            for code in l.iter().filter_map(|c| lang::code(c)) {
                if !kept.iter().any(|k| k == code) {
                    kept.push(code.into());
                }
            }
            *l = kept;
        }
        self
    }
}

struct Kept {
    now: Settings,
    store: Store,
}

impl Global for Kept {}

pub fn load(store: &Store, cx: &mut App) {
    let now = store.settings().sound();
    if now.console {
        crate::debug::switch(true);
    }
    cx.set_global(Kept {
        now,
        store: store.clone(),
    });
}

pub fn get(cx: &App) -> Settings {
    cx.global::<Kept>().now.clone()
}

/// Works at once. When the file cannot be written it lasts until the app
/// closes.
pub fn change(cx: &mut App, f: impl FnOnce(&mut Settings)) {
    let kept = cx.global_mut::<Kept>();
    let before = kept.now.clone();
    f(&mut kept.now);
    if kept.now != before {
        crate::debug::switch(kept.now.console);
        let _ = kept.store.keep_settings(&kept.now);
    }
}
