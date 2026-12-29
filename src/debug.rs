//! What the app asked, what came back and what it made of it, for the debug
//! console. Only in memory, and only while the console is switched on.
//!
//! People paste this in public places: no addresses, names, titles, ids, keys
//! or search words may get in here.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::api::Error;

/// Older lines go.
const LINES: usize = 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Since the app started.
    pub at: Duration,
    pub from: &'static str,
    pub words: String,
    pub bad: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Got {
    Yes,
    No,
    /// It should have worked.
    Bad,
}

/// One thing a film or an episode can have.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub what: &'static str,
    pub got: Got,
    pub words: String,
}

#[derive(Default)]
struct Kept {
    lines: VecDeque<Line>,
    /// What is playing, as "S02E05", and what we know about it.
    playing: Option<(String, Vec<Check>)>,
}

static ON: AtomicBool = AtomicBool::new(false);
static CHANGES: AtomicU64 = AtomicU64::new(0);
static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn read() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

fn write(f: impl FnOnce(&mut Kept)) {
    f(&mut read());
    CHANGES.fetch_add(1, Relaxed);
}

/// Off forgets everything.
pub fn switch(on: bool) {
    LazyLock::force(&START);
    if ON.swap(on, Relaxed) && !on {
        write(|k| *k = Kept::default());
    }
}

pub fn on() -> bool {
    ON.load(Relaxed)
}

/// Goes up when there is something new to show.
pub fn changes() -> u64 {
    CHANGES.load(Relaxed)
}

pub fn lines() -> Vec<Line> {
    read().lines.iter().cloned().collect()
}

pub fn playing() -> Option<(String, Vec<Check>)> {
    read().playing.clone()
}

pub fn clear() {
    write(|k| k.lines.clear());
}

pub fn say(from: &'static str, words: impl Into<String>) {
    add(from, words.into(), false);
}

pub fn trouble(from: &'static str, words: impl Into<String>) {
    add(from, words.into(), true);
}

fn add(from: &'static str, words: String, bad: bool) {
    if !on() {
        return;
    }
    let at = START.elapsed();
    write(|k| {
        if k.lines.len() == LINES {
            k.lines.pop_front();
        }
        k.lines.push_back(Line {
            at,
            from,
            words,
            bad,
        })
    });
}

pub fn set_playing(what: Option<(String, Vec<Check>)>) {
    if on() {
        write(|k| k.playing = what);
    }
}

/// Does a request to the server, and writes down how it went.
pub fn watched<T>(
    how: &str,
    path: &str,
    ask: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    if !on() {
        return ask();
    }
    let since = Instant::now();
    let r = ask();
    // Posters come by the hundred, and some are missing: only the ones that
    // fail in another way are news.
    let poster = path.contains("/Images/");
    let words = |end: &str| {
        let ms = since.elapsed().as_millis();
        format!("{how} {}  {end}, {ms} ms", plain(path))
    };
    match &r {
        Ok(_) | Err(Error::Gone) if poster => {}
        Ok(_) => say("Server", words("OK")),
        Err(e) => trouble("Server", words(&why(*e))),
    }
    r
}

pub fn why(e: Error) -> String {
    match e {
        Error::NoAnswer => "no answer".into(),
        Error::NotJellyfin => "an answer Kinocta does not understand".into(),
        Error::Certificate => "certificate not trusted".into(),
        Error::NotSetUp => "server not set up".into(),
        Error::Denied => "not allowed (401 or 403)".into(),
        Error::Gone => "not found (404)".into(),
        Error::NoSmaller => "no smaller copy for this account".into(),
        Error::Server(n) => format!("server error ({n})"),
    }
}

/// The path without what comes after "?", and without ids.
fn plain(path: &str) -> String {
    let path = path.split('?').next().unwrap_or("");
    let safe = |p: &str| {
        // Jellyfin's own words begin with a big letter.
        let big = p.is_empty() || p.starts_with(|c: char| c.is_ascii_uppercase());
        let word = big && p.len() <= 24 && p.bytes().all(|b| b.is_ascii_alphabetic());
        let number = p.len() <= 8 && p.trim_end_matches(".jpg").parse::<u32>().is_ok();
        word || number
    };
    path.split('/')
        .map(|p| if safe(p) { p } else { "…" })
        .collect::<Vec<_>>()
        .join("/")
}

/// Everything as text, to paste in a report.
pub fn text(server: Option<&str>) -> String {
    let mut s = format!("Kinocta {}", crate::VERSION);
    if let Some(v) = server {
        s += &format!(", Jellyfin {v}");
    }
    s += &format!(", {} {}\n", std::env::consts::OS, std::env::consts::ARCH);
    if let Some((what, checks)) = playing() {
        s += &format!("\nPlaying: {what}\n");
        for c in checks {
            let mark = match c.got {
                Got::Yes => "yes",
                Got::No => "no",
                Got::Bad => "PROBLEM",
            };
            s += &format!("{}: {mark}. {}\n", c.what, c.words);
        }
    }
    s += "\nLog\n";
    for l in lines() {
        let bad = if l.bad { "PROBLEM " } else { "" };
        s += &format!("{} {} {bad}{}\n", time(l.at), l.from, l.words);
    }
    s
}

pub fn time(at: Duration) -> String {
    let s = at.as_secs();
    format!(
        "{}:{:02}:{:02}.{}",
        s / 3600,
        s / 60 % 60,
        s % 60,
        at.subsec_millis() / 100
    )
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn leaves_ids_and_words_out() {
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(plain(&format!("/MediaSegments/{id}")), "/MediaSegments/…");
        assert_eq!(
            plain(&format!("/Items?userId={id}&searchTerm=secret")),
            "/Items"
        );
        assert_eq!(
            plain(&format!("/Videos/{id}/Trickplay/320/2.jpg?mediaSourceId=x")),
            "/Videos/…/Trickplay/320/2.jpg"
        );
        assert_eq!(plain("/Users/some.body-1"), "/Users/…");
        assert_eq!(plain("/Shows/maps/Episodes"), "/Shows/…/Episodes");
        assert_eq!(plain(&"a".repeat(32)), "…");
    }
}
