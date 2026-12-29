//! Languages, and which sound and subtitles fit what somebody wants.

use serde::{Deserialize, Serialize};

use crate::library::Choice;

/// The codes files use, the usual one first, and the name.
pub const ALL: [(&[&str], &str); 52] = [
    (&["ara", "ar"], "Arabic"),
    (&["baq", "eus", "eu"], "Basque"),
    (&["ben", "bn"], "Bengali"),
    (&["bul", "bg"], "Bulgarian"),
    (&["cat", "ca"], "Catalan"),
    (&["chi", "zho", "zh"], "Chinese"),
    (&["hrv", "hr"], "Croatian"),
    (&["cze", "ces", "cs"], "Czech"),
    (&["dan", "da"], "Danish"),
    (&["dut", "nld", "nl"], "Dutch"),
    (&["eng", "en"], "English"),
    (&["est", "et"], "Estonian"),
    (&["fil"], "Filipino"),
    (&["fin", "fi"], "Finnish"),
    (&["fre", "fra", "fr"], "French"),
    (&["glg", "gl"], "Galician"),
    (&["ger", "deu", "de"], "German"),
    (&["gre", "ell", "el"], "Greek"),
    (&["guj", "gu"], "Gujarati"),
    (&["heb", "he"], "Hebrew"),
    (&["hin", "hi"], "Hindi"),
    (&["hun", "hu"], "Hungarian"),
    (&["ice", "isl", "is"], "Icelandic"),
    (&["ind", "id"], "Indonesian"),
    (&["ita", "it"], "Italian"),
    (&["jpn", "ja"], "Japanese"),
    (&["kan", "kn"], "Kannada"),
    (&["kor", "ko"], "Korean"),
    (&["lav", "lv"], "Latvian"),
    (&["lit", "lt"], "Lithuanian"),
    (&["may", "msa", "ms"], "Malay"),
    (&["mal", "ml"], "Malayalam"),
    (&["mar", "mr"], "Marathi"),
    (&["nor", "nob", "nno", "no"], "Norwegian"),
    (&["fas", "per", "fa"], "Persian"),
    (&["pol", "pl"], "Polish"),
    (&["por", "pt"], "Portuguese"),
    (&["pan", "pa"], "Punjabi"),
    (&["rum", "ron", "ro"], "Romanian"),
    (&["rus", "ru"], "Russian"),
    (&["srp", "sr"], "Serbian"),
    (&["slo", "slk", "sk"], "Slovak"),
    (&["slv", "sl"], "Slovenian"),
    (&["spa", "es"], "Spanish"),
    (&["swe", "sv"], "Swedish"),
    (&["tam", "ta"], "Tamil"),
    (&["tel", "te"], "Telugu"),
    (&["tha", "th"], "Thai"),
    (&["tur", "tr"], "Turkish"),
    (&["ukr", "uk"], "Ukrainian"),
    (&["urd", "ur"], "Urdu"),
    (&["vie", "vi"], "Vietnamese"),
];

fn known(code: &str) -> Option<&'static (&'static [&'static str], &'static str)> {
    // "pt-BR" is Portuguese.
    let code = code.split(['-', '_']).next()?.to_lowercase();
    ALL.iter().find(|l| l.0.contains(&code.as_str()))
}

pub fn name(code: &str) -> String {
    match known(code) {
        Some(l) => l.1.to_owned(),
        None if code == "und" => "Unknown language".into(),
        None => code.to_owned(),
    }
}

/// The usual code of a language we know.
pub fn code(code: &str) -> Option<&'static str> {
    known(code).map(|l| l.0[0])
}

/// The language of a "language|title".
pub fn of(key: &str) -> &str {
    key.split('|').next().unwrap_or("")
}

/// "ger" and "de" are the same. No language is like no other.
fn same(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && name(a) == name(b)
}

/// When subtitles are shown without asking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Show {
    /// As the file says.
    #[default]
    File,
    Always,
    /// When the sound is not in a language of the subtitles.
    Foreign,
    Never,
}

/// What somebody wants everywhere, as codes, the dearest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Languages {
    pub audio: Vec<String>,
    pub subtitles: Vec<String>,
    pub show: Show,
}

impl Languages {
    pub fn list(&mut self, audio: bool) -> &mut Vec<String> {
        match audio {
            true => &mut self.audio,
            false => &mut self.subtitles,
        }
    }

    /// Somebody who adds a first language to read wants to see it used.
    pub fn add(&mut self, audio: bool, code: String) {
        if !audio && self.subtitles.is_empty() && self.show == Show::File {
            self.show = Show::Foreign;
        }
        self.list(audio).push(code);
    }
}

/// One sound or one kind of subtitles in a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Voice {
    pub audio: bool,
    /// "language|title"
    pub key: String,
    /// The file plays it by itself.
    pub first: bool,
    pub forced: bool,
}

/// A comment track or the translated signs are not what somebody means by a
/// language.
fn aside(audio: bool, key: &str, forced: bool) -> bool {
    let title = key.split_once('|').map_or("", |k| k.1).to_lowercase();
    let words: &[&str] = match audio {
        true => &["comment", "descri"],
        false => &["sign", "song", "forced"],
    };
    forced || words.iter().any(|w| title.contains(w))
}

/// The one that is meant by "language|title": the same one, or the best in that
/// language. `look` says (audio, key, forced).
pub fn best<'a, T>(
    all: impl Iterator<Item = &'a T> + Clone,
    look: impl Fn(&T) -> (bool, &str, bool),
    want: &str,
) -> Option<&'a T> {
    let exact = all.clone().filter(|t| look(t).1 == want);
    // Some files do not name the forced ones: two with one key.
    let exact = exact.min_by_key(|t| look(t).2);
    exact.or_else(|| {
        all.filter(|t| same(of(look(t).1), of(want)))
            .min_by_key(|t| {
                let (audio, key, forced) = look(t);
                aside(audio, key, forced)
            })
    })
}

/// What to play from this file: what was chosen for the show, else what is
/// wanted everywhere, else (`None`) what the file says.
pub fn choose(chosen: &Choice, l: &Languages, file: &[Voice]) -> Choice {
    let find = |audio: bool, want: &str| {
        let some = file.iter().filter(|v| v.audio == audio);
        best(some, |v| (v.audio, &v.key, v.forced), want)
    };
    let first_of = |audio: bool, l: &[String]| l.iter().find_map(|c| find(audio, c));

    let chosen_audio = chosen.audio.as_deref().and_then(|k| find(true, k));
    let audio = chosen_audio.or_else(|| first_of(true, &l.audio));
    let sounds = || file.iter().filter(|v| v.audio);
    let heard = audio
        .or_else(|| sounds().find(|v| v.first))
        .or(sounds().next());

    let off = || Some("no".to_owned());
    let key = |v: &Voice| Some(v.key.clone());
    let chosen_subtitles = chosen.subtitles.as_deref();
    let subtitles = match chosen_subtitles.and_then(|k| find(false, k)) {
        _ if chosen_subtitles == Some("no") => off(),
        Some(v) => key(v),
        None => {
            let understood = heard.filter(|h| l.subtitles.iter().any(|s| same(of(&h.key), s)));
            match (l.show, understood) {
                (Show::Never, _) => off(),
                (Show::File, _) => None,
                (Show::Foreign, Some(h)) => {
                    // Only the parts in another language, if they can be told
                    // apart from the whole.
                    let all = || file.iter().filter(|v| !v.audio);
                    let forced = all().find(|v| v.forced && same(of(&v.key), of(&h.key)));
                    let alone = |v: &&Voice| all().filter(|o| o.key == v.key).count() == 1;
                    forced.filter(alone).map_or_else(off, key)
                }
                _ => first_of(false, &l.subtitles).and_then(key),
            }
        }
    };
    Choice {
        audio: audio.map(|v| v.key.clone()),
        subtitles,
        delay: chosen.delay,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(key: &str) -> Voice {
        Voice {
            audio: key.starts_with('a'),
            key: key[1..].into(),
            ..Default::default()
        }
    }

    fn want(audio: &[&str], subtitles: &[&str], show: Show) -> Languages {
        let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
        Languages {
            audio: own(audio),
            subtitles: own(subtitles),
            show,
        }
    }

    fn picked(chosen: &Choice, l: &Languages, file: &[Voice]) -> (String, String) {
        let c = choose(chosen, l, file);
        let or = |s: Option<String>| s.unwrap_or("file".into());
        (or(c.audio), or(c.subtitles))
    }

    #[test]
    fn takes_the_first_language_a_file_has() {
        let none = Choice::default();
        let l = want(&["jpn", "eng"], &["eng"], Show::Foreign);
        let both = ["aeng|", "aja|Stereo", "seng|Signs", "seng|Full"].map(voice);
        let r = picked(&none, &l, &both);
        assert_eq!(r, ("ja|Stereo".into(), "eng|Full".into()));

        // No Japanese: English, and no subtitles for somebody who reads it.
        let r = picked(&none, &l, &["aru|", "aeng|", "seng|"].map(voice));
        assert_eq!(r, ("eng|".into(), "no".into()));

        // Neither: the file decides about the sound, subtitles help.
        let r = picked(&none, &l, &["aru|", "seng|"].map(voice));
        assert_eq!(r, ("file".into(), "eng|".into()));

        // Nothing wanted: all as the file says.
        let r = picked(&none, &Languages::default(), &both);
        assert_eq!(r, ("file".into(), "file".into()));
    }

    #[test]
    fn a_choice_for_the_show_comes_first() {
        let l = want(&["eng"], &["eng"], Show::Never);
        let file = ["aeng|", "ajpn|", "sger|", "seng|"].map(voice);
        let c = Choice {
            audio: Some("jpn|".into()),
            subtitles: Some("deu|Full".into()),
            delay: 3,
        };
        assert_eq!(picked(&c, &l, &file), ("jpn|".into(), "ger|".into()));
        assert_eq!(choose(&c, &l, &file).delay, 3);

        // This episode does not have it: the settings again.
        let r = picked(&c, &l, &["aeng|", "seng|"].map(voice));
        assert_eq!(r, ("eng|".into(), "no".into()));

        let off = Choice {
            subtitles: Some("no".into()),
            ..Default::default()
        };
        let l = want(&[], &["eng"], Show::Always);
        assert_eq!(picked(&off, &l, &file).1, "no");
    }

    #[test]
    fn keeps_forced_subtitles_for_what_is_not_understood() {
        let l = want(&["eng"], &["eng"], Show::Foreign);
        let mut file = ["aeng|", "aeng|Commentary", "seng|Forced", "seng|"].map(voice);
        file[2].forced = true;
        let r = picked(&Choice::default(), &l, &file);
        assert_eq!(r, ("eng|".into(), "eng|Forced".into()));

        // Without names they cannot be told apart later: better none.
        file[2].key = "eng|".into();
        assert_eq!(picked(&Choice::default(), &l, &file).1, "no");
        let always = want(&[], &["eng"], Show::Always);
        let whole = best(
            file.iter().filter(|v| !v.audio),
            |v| (false, &v.key, v.forced),
            "eng|",
        );
        assert!(!whole.unwrap().forced);
        assert_eq!(picked(&Choice::default(), &always, &file).1, "eng|");
    }

    #[test]
    fn knows_the_codes_files_use() {
        assert_eq!(
            (name("deu"), name("ger"), name("de-AT")),
            ("German".into(), "German".into(), "German".into())
        );
        assert_eq!(
            (name("xyz"), name("und")),
            ("xyz".into(), "Unknown language".into())
        );
        assert_eq!(code("ja"), Some("jpn"));
        assert!(!same("", ""));
    }
}
