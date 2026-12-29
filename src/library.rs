//! Films, shows and episodes, as the server tells them. Nothing here is kept
//! on disk. Calls block, like everything in `api`.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::json;

use crate::api::{escape, Client, Error, Result};
use crate::lang::{self, Languages, Voice};

/// The server counts time in ten-millionths of a second.
const TICKS: f64 = 10_000_000.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Kind {
    Movie,
    Series,
    Season,
    Episode,
    /// A collection.
    BoxSet,
    #[default]
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Item {
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(rename = "Type")]
    pub kind: Kind,
    pub series_id: Option<String>,
    pub season_id: Option<String>,
    /// When it came to the server. Written so that text order is time order.
    pub date_created: Option<String>,
    pub series_name: Option<String>,
    pub season_name: Option<String>,
    #[serde(rename = "ParentIndexNumber")]
    pub season: Option<i64>,
    #[serde(rename = "IndexNumber")]
    pub number: Option<i64>,
    pub run_time_ticks: Option<i64>,
    #[serde(rename = "ProductionYear")]
    pub year: Option<i64>,
    pub overview: Option<String>,
    pub official_rating: Option<String>,
    pub community_rating: Option<f64>,
    #[serde(deserialize_with = "or_default")]
    pub genres: Vec<String>,
    #[serde(deserialize_with = "or_default")]
    image_tags: ImageTags,
    #[serde(deserialize_with = "or_default")]
    backdrop_image_tags: Vec<String>,
    parent_backdrop_item_id: Option<String>,
    #[serde(deserialize_with = "or_default")]
    parent_backdrop_image_tags: Vec<String>,
    series_primary_image_tag: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub user_data: UserData,
    #[serde(deserialize_with = "or_default")]
    media_sources: Vec<Source>,
    #[serde(deserialize_with = "or_default")]
    pub people: Vec<Person>,
    #[serde(deserialize_with = "or_default")]
    chapters: Vec<Chapter>,
    /// Small pictures of the film: file id, then their width.
    #[serde(deserialize_with = "or_default")]
    trickplay: HashMap<String, HashMap<String, Strip>>,
}

/// A part of a film with a name.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Mark {
    /// "Intro", "Outro" (the credits), "Recap", "Preview" or "Commercial".
    #[serde(rename = "Type")]
    pub kind: String,
    start_ticks: i64,
    end_ticks: i64,
}

impl Mark {
    /// In seconds.
    pub fn start(&self) -> f64 {
        self.start_ticks as f64 / TICKS
    }

    pub fn end(&self) -> f64 {
        self.end_ticks as f64 / TICKS
    }
}

/// Where a chapter begins.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Chapter {
    start_position_ticks: i64,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
}

impl Chapter {
    /// In seconds.
    pub fn start(&self) -> f64 {
        self.start_position_ticks as f64 / TICKS
    }
}

/// Small pictures of a film at even steps, many together on each sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Strip {
    pub width: u32,
    pub height: u32,
    tile_width: u32,
    tile_height: u32,
    pub thumbnail_count: u32,
    /// In milliseconds.
    interval: u32,
}

impl Strip {
    fn sound(&self) -> bool {
        let all = [
            self.width,
            self.height,
            self.tile_width,
            self.tile_height,
            self.thumbnail_count,
            self.interval,
        ];
        all.iter().all(|n| *n > 0)
    }

    /// Where the picture for this second is: sheet, column, row.
    pub fn at(&self, seconds: f64) -> (u32, u32, u32) {
        let n = (seconds.max(0.) * 1000. / self.interval as f64) as u32;
        let n = n.min(self.thumbnail_count - 1);
        let on_sheet = n % (self.tile_width * self.tile_height);
        (
            n / (self.tile_width * self.tile_height),
            on_sheet % self.tile_width,
            on_sheet / self.tile_width,
        )
    }
}

impl Item {
    /// The pictures for one file: big enough to see, and no bigger.
    fn strip(&self, source: &str) -> Option<Strip> {
        let plain = |s: &str| s.replace('-', "").to_lowercase();
        let (_, sizes) = self
            .trickplay
            .iter()
            .find(|(k, _)| plain(k) == plain(source))?;
        let good = || sizes.values().filter(|s| s.sound());
        good()
            .filter(|s| s.width >= 300)
            .min_by_key(|s| s.width)
            .or_else(|| good().max_by_key(|s| s.width))
            .copied()
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Person {
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    pub role: Option<String>,
    #[serde(rename = "Type")]
    pub kind: Option<String>,
    primary_image_tag: Option<String>,
}

/// The languages of these, sound and subtitles, as the files call them.
pub fn languages_of<'a>(some: impl IntoIterator<Item = &'a Item>) -> [Vec<String>; 2] {
    let voices = some.into_iter().flat_map(|i| &i.media_sources);
    let voices = voices.flat_map(|s| &s.media_streams);
    let mut l: [Vec<String>; 2] = Default::default();
    for v in voices.filter_map(Stream::voice) {
        let (code, l) = (lang::of(&v.key), &mut l[usize::from(!v.audio)]);
        let known = lang::code(code).is_some();
        if known && !l.iter().any(|c| lang::name(c) == lang::name(code)) {
            l.push(code.to_owned());
        }
    }
    for l in &mut l {
        l.sort_by_key(|c| lang::name(c));
    }
    l
}

impl Person {
    /// In front of the camera, or the director. Not the many others.
    pub fn on_screen(&self) -> bool {
        matches!(
            self.kind.as_deref(),
            Some("Actor" | "GuestStar" | "Director")
        )
    }

    pub fn picture(&self) -> Option<String> {
        let tag = self.primary_image_tag.as_ref()?;
        let size = "fillWidth=240&fillHeight=320&quality=90";
        Some(format!(
            "/Items/{}/Images/Primary?{size}&tag={tag}",
            self.id
        ))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct ImageTags {
    primary: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct UserData {
    pub played: bool,
    playback_position_ticks: i64,
    pub unplayed_item_count: Option<i64>,
    pub likes: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Source {
    id: Option<String>,
    #[serde(deserialize_with = "or_default")]
    media_streams: Vec<Stream>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Stream {
    #[serde(rename = "Type")]
    kind: Option<String>,
    codec: Option<String>,
    language: Option<String>,
    display_title: Option<String>,
    index: i64,
    width: Option<i64>,
    video_range: Option<String>,
    is_external: bool,
    is_default: bool,
    is_forced: bool,
    title: Option<String>,
    is_text_subtitle_stream: bool,
}

/// `null` where a value is expected means "nothing", not a broken answer.
fn or_default<'d, D, T>(d: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'d>,
    T: Deserialize<'d> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Clone, Copy, PartialEq)]
pub enum Shape {
    /// 2:3, films and shows.
    Poster,
    /// 16:9, episodes.
    Still,
    /// The whole window.
    Backdrop,
}

impl Item {
    pub fn seconds(&self) -> f64 {
        self.run_time_ticks.unwrap_or(0) as f64 / TICKS
    }

    /// Where the person stopped, in seconds. 0 when not started.
    pub fn position(&self) -> f64 {
        self.user_data.playback_position_ticks as f64 / TICKS
    }

    pub fn set_position(&mut self, seconds: f64) {
        self.user_data.playback_position_ticks = (seconds * TICKS) as i64;
    }

    /// 0 to 1, or `None` when it is not started.
    pub fn progress(&self) -> Option<f32> {
        let (at, all) = (self.position(), self.seconds());
        (at > 0. && all > 0.).then(|| (at / all).clamp(0.02, 1.) as f32)
    }

    /// The show an episode or season belongs to, with what is known so far.
    pub fn show(&self) -> Option<Item> {
        Some(Item {
            id: self.series_id.clone()?,
            name: self.title().to_owned(),
            kind: Kind::Series,
            ..Default::default()
        })
    }

    /// "4K  ·  HDR  ·  Audio: English, Hindi  ·  3 subtitles"
    pub fn quality(&self) -> String {
        let Some(s) = self.media_sources.first() else {
            return String::new();
        };
        let of = |k: &'static str| {
            let l = s.media_streams.iter();
            l.filter(move |s| s.kind.as_deref() == Some(k))
        };
        let mut l = vec![];
        if let Some(v) = of("Video").next() {
            l.push(match v.width.unwrap_or(0) {
                3000.. => "4K".to_owned(),
                1800.. => "1080p".into(),
                1200.. => "720p".into(),
                _ => "SD".into(),
            });
            l.extend(v.video_range.clone().filter(|r| r == "HDR"));
        }
        let mut heard: Vec<String> = vec![];
        for a in of("Audio") {
            let name = lang::name(a.language.as_deref().unwrap_or("und"));
            if !heard.contains(&name) {
                heard.push(name);
            }
        }
        if !heard.is_empty() {
            l.push(format!("Audio: {}", heard.join(", ")));
        }
        l.push(match of("Subtitle").count() {
            0 => "No subtitles".into(),
            1 => "1 subtitle".into(),
            n => format!("{n} subtitles"),
        });
        l.join("  ·  ")
    }

    pub fn liked(&self) -> bool {
        self.user_data.likes == Some(true)
    }

    /// "S2 E4", or "Special 3".
    pub fn code(&self) -> String {
        match (self.season, self.number) {
            (Some(0), Some(n)) => format!("Special {n}"),
            (Some(s), Some(n)) => format!("S{s} E{n}"),
            (_, Some(n)) => format!("Episode {n}"),
            _ => String::new(),
        }
    }

    /// The name people know it by: for an episode that is the show.
    pub fn title(&self) -> &str {
        match self.kind {
            Kind::Episode | Kind::Season => self.series_name.as_deref().unwrap_or(&self.name),
            _ => &self.name,
        }
    }

    #[cfg_attr(any(test, not(debug_assertions)), allow(dead_code))]
    pub fn has_still(&self) -> bool {
        self.image_tags.primary.is_some()
    }

    pub fn picture(&self, shape: Shape) -> Option<String> {
        let own = self.image_tags.primary.as_ref();
        let series = self
            .series_id
            .as_ref()
            .zip(self.series_primary_image_tag.as_ref());
        // Servers leave the show's artwork out of some lists. Ask by the show.
        let unnamed = String::new();
        let show = self.series_id.as_ref().map(|id| (id, &unnamed));
        let backdrop = match self.backdrop_image_tags.first() {
            Some(t) => Some((&self.id, t)),
            None => self
                .parent_backdrop_item_id
                .as_ref()
                .zip(self.parent_backdrop_image_tags.first())
                .or(show)
                // No wide artwork: the poster is better than nothing.
                .or(own
                    .map(|t| (&self.id, t))
                    .filter(|_| shape == Shape::Backdrop)),
        };
        let (kind, (id, tag), size) = match shape {
            Shape::Poster => {
                let own = own.map(|t| (&self.id, t));
                let best = match self.kind {
                    Kind::Episode => series.or(own),
                    _ => own.or(series),
                };
                ("Primary", best?, "fillWidth=360&fillHeight=540")
            }
            Shape::Still if self.kind == Kind::Episode && own.is_some() => {
                ("Primary", (&self.id, own?), "fillWidth=560&fillHeight=315")
            }
            Shape::Still => ("Backdrop/0", backdrop?, "fillWidth=560&fillHeight=315"),
            Shape::Backdrop => {
                let b = backdrop?;
                let poster = own == Some(b.1) && b.0 == &self.id;
                let kind = if poster { "Primary" } else { "Backdrop/0" };
                (kind, b, "maxWidth=1920")
            }
        };
        let tag = match tag.is_empty() {
            true => String::new(),
            false => format!("&tag={tag}"),
        };
        Some(format!("/Items/{id}/Images/{kind}?{size}&quality=90{tag}"))
    }
}

#[derive(Deserialize)]
struct Page {
    #[serde(rename = "Items")]
    items: Vec<Item>,
}

/// Few details: enough to draw a card, quick for the server.
const FEW: &str = "EnableImageTypes=Primary,Backdrop&ImageTypeLimit=1&EnableTotalRecordCount=false";

impl Stream {
    /// The same key as the track has in the player.
    fn key(&self) -> String {
        let title = match self.is_external {
            true => self.display_title.as_deref(),
            false => self.title.as_deref(),
        };
        let lang = self.language.as_deref();
        format!("{}|{}", lang.unwrap_or(""), title.unwrap_or(""))
    }

    fn voice(&self) -> Option<Voice> {
        let audio = match self.kind.as_deref() {
            Some("Audio") => true,
            Some("Subtitle") => false,
            _ => return None,
        };
        Some(Voice {
            audio,
            key: self.key(),
            first: self.is_default,
            forced: self.is_forced,
        })
    }
}

/// Subtitles in a file of their own.
#[derive(Clone, Debug, PartialEq)]
pub struct Beside {
    pub url: String,
    pub name: String,
    pub lang: String,
    /// "language|title", like a track of the player.
    pub key: String,
    /// The ones to show when nobody chose any.
    pub first: bool,
    pub forced: bool,
}

/// Where a file starts and what belongs to it.
pub struct Playable {
    pub url: String,
    pub source: String,
    /// The sound and subtitles to play.
    pub want: Choice,
    pub subtitles: Vec<Beside>,
    /// Pictures for the seek bar, if the server has made them.
    pub strip: Option<Strip>,
    /// In order. Empty when there is only one.
    pub chapters: Vec<Chapter>,
    /// Set when the server makes a smaller copy while we watch.
    pub smaller: Option<Smaller>,
    /// All the server says about the file, for the details.
    pub file: serde_json::Value,
}

/// A copy the server makes has one sound track. The others are only known by
/// the server, so choosing one means asking for another copy.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Smaller {
    /// The server's name for this copy, to say when it can stop.
    pub session: String,
    /// Number, name, and "language|title".
    pub sounds: Vec<(i64, String, String)>,
    pub sound: Option<i64>,
    /// The file also has subtitles that are pictures. A copy cannot show them.
    pub drawn: bool,
}

/// How good the picture is.
pub struct Quality {
    pub name: &'static str,
    pub hint: &'static str,
    wide: u32,
    /// Bits a second, sound included.
    rate: u32,
}

/// The first is the file as it is. The place in this list is kept in
/// the settings: add new ones at the end.
pub const QUALITIES: [Quality; 4] = [
    Quality {
        name: "Original",
        hint: "The file as it is",
        wide: 0,
        rate: 0,
    },
    Quality {
        name: "1080p",
        hint: "8 Mbit/s",
        wide: 1920,
        rate: 8_000_000,
    },
    Quality {
        name: "720p",
        hint: "4 Mbit/s",
        wide: 1280,
        rate: 4_000_000,
    },
    Quality {
        name: "480p",
        hint: "1.5 Mbit/s",
        wide: 854,
        rate: 1_500_000,
    },
];

/// What somebody chose for a show or film. "language|title" of a track, or "no"
/// for none. `None`: never chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub audio: Option<String>,
    pub subtitles: Option<String>,
    /// How much later the subtitles come, in tenths of a second.
    pub delay: i32,
}

/// A client that asks as one person.
#[derive(Clone)]
pub struct Library {
    pub client: Client,
    pub user: String,
}

impl Library {
    fn list(&self, path: &str) -> Result<Vec<Item>> {
        let sep = if path.contains('?') { '&' } else { '?' };
        self.client
            .get::<Page>(&format!("{path}{sep}userId={}&{FEW}", self.user))
            .map(|p| p.items)
    }

    pub fn resume(&self) -> Result<Vec<Item>> {
        self.list("/UserItems/Resume?mediaTypes=Video&limit=20&fields=Overview")
    }

    pub fn next_up(&self) -> Result<Vec<Item>> {
        self.list("/Shows/NextUp?limit=20&enableResumable=false&fields=Overview")
    }

    pub fn watchlist(&self) -> Result<Vec<Item>> {
        self.list("/Items?filters=Likes&recursive=true&includeItemTypes=Movie,Series,Season,Episode&sortBy=SortName&limit=500&fields=Overview")
    }

    /// Good things this person has not finished, for an empty watchlist.
    pub fn suggestions(&self) -> Result<Vec<Item>> {
        let mut l = self.list("/Items?includeItemTypes=Movie,Series&recursive=true&filters=IsUnplayed&sortBy=CommunityRating,SortName&sortOrder=Descending&limit=60")?;
        l.retain(|i| !i.liked() && !i.user_data.played && i.position() == 0.);
        l.truncate(18);
        Ok(l)
    }

    /// New films, or shows with new episodes.
    pub fn newest(&self, kind: Kind) -> Result<Vec<Item>> {
        self.client.get(&format!(
            "/Items/Latest?userId={}&includeItemTypes={kind:?}&groupItems=true&limit=20&fields=Overview&{FEW}",
            self.user
        ))
    }

    /// All films, or all shows.
    pub fn all(&self, kind: Kind) -> Result<Vec<Item>> {
        self.list(&format!(
            "/Items?includeItemTypes={kind:?}&recursive=true&sortBy=SortName&fields=Genres,DateCreated"
        ))
    }

    /// The seasons of a show, for their marks.
    pub fn seasons(&self, show: &str) -> Result<Vec<Item>> {
        self.list(&format!("/Shows/{}/Seasons", escape(show)))
    }

    pub fn collections(&self) -> Result<Vec<Item>> {
        self.list("/Items?includeItemTypes=BoxSet&recursive=true&sortBy=SortName")
    }

    /// What is in a collection, the oldest first.
    pub fn collection(&self, id: &str) -> Result<Vec<Item>> {
        self.list(&format!(
            "/Items?parentId={}&sortBy=PremiereDate,ProductionYear,SortName",
            escape(id)
        ))
    }

    /// The films and shows somebody is in, the newest first, then single
    /// episodes of other shows.
    pub fn with_person(&self, id: &str) -> Result<Vec<Item>> {
        let by = |what: &str| {
            self.list(&format!(
                "/Items?personIds={}&includeItemTypes={what}&recursive=true&sortBy=PremiereDate,ProductionYear,SortName&sortOrder=Descending&limit=300",
                escape(id)
            ))
        };
        let mut l = by("Movie,Series")?;
        let mut one = by("Episode")?;
        one.retain(|e| l.iter().all(|i| Some(&i.id) != e.series_id.as_ref()));
        l.extend(one);
        Ok(l)
    }

    pub fn search(&self, words: &str) -> Result<Vec<Item>> {
        let mut l = self.list(&format!(
            "/Items?includeItemTypes=Movie,Series,Episode&recursive=true&limit=60&searchTerm={}",
            escape(words)
        ))?;
        // A long show would bury everything else under its episodes.
        l.sort_by_key(|i| i.kind == Kind::Episode);
        Ok(l)
    }

    pub fn similar(&self, id: &str) -> Result<Vec<Item>> {
        self.list(&format!("/Items/{}/Similar?limit=16", escape(id)))
    }

    pub fn item(&self, id: &str) -> Result<Item> {
        self.item_as(id)
    }

    fn item_as<T: serde::de::DeserializeOwned>(&self, id: &str) -> Result<T> {
        self.client
            .get(&format!("/Items/{}?userId={}", escape(id), self.user))
    }

    /// Every episode of a show in one go, in the order they are watched.
    /// Measured on a real server: 1,151 episodes in 0.8 s, one season alone
    /// 0.6 s. So all at once, and changing season costs nothing.
    pub fn episodes(&self, show: &str) -> Result<Vec<Item>> {
        let mut l = self.list(&format!(
            "/Shows/{}/Episodes?isMissing=false&fields=Overview",
            escape(show)
        ))?;
        // Specials last.
        l.sort_by_key(|e| {
            let s = e.season.unwrap_or(i64::MAX);
            (s == 0, s, e.number.unwrap_or(i64::MAX))
        });
        Ok(l)
    }

    pub fn next_of(&self, show: &str) -> Result<Option<Item>> {
        self.list(&format!("/Shows/NextUp?limit=1&seriesId={}", escape(show)))
            .map(|l| l.into_iter().next())
    }

    pub fn set_played(&self, id: &str, on: bool) -> Result<()> {
        let path = format!("/UserPlayedItems/{}?userId={}", escape(id), self.user);
        match on {
            true => self.client.tell(&path, json!({})),
            false => self.client.take_back(&path),
        }
    }

    /// The watchlist is the server's own "like" mark. Favourites stay apart.
    pub fn set_liked(&self, id: &str, on: bool) -> Result<()> {
        let path = format!("/UserItems/{}/Rating?userId={}", escape(id), self.user);
        match on {
            true => self.client.tell(&format!("{path}&likes=true"), json!({})),
            false => self.client.take_back(&path),
        }
    }

    /// `quality` is a place in `QUALITIES`.
    pub fn playable(
        &self,
        id: &str,
        quality: usize,
        chosen: &Choice,
        languages: &Languages,
    ) -> Result<Playable> {
        let mut all: serde_json::Value = self.item_as(id)?;
        let file = all["MediaSources"][0].clone();
        let item: Item = serde_json::from_value(all.take()).map_err(|_| Error::NotJellyfin)?;
        let source = item.media_sources.first().cloned().unwrap_or_default();
        let sid = source.id.clone().unwrap_or_else(|| id.to_owned());
        let strip = item.strip(&sid);
        let mut chapters = item.chapters.clone();
        chapters.sort_by_key(|c| c.start_position_ticks);
        if chapters.len() < 2 {
            chapters.clear();
        }
        let base = &self.client.url;
        let quality = QUALITIES.get(quality).filter(|q| q.rate > 0);
        // A smaller copy comes without subtitles that are pictures.
        let copy = quality.is_some();
        let voices: Vec<Voice> = (source.media_streams.iter())
            .filter(|s| {
                !copy
                    || s.is_external
                    || s.kind.as_deref() != Some("Subtitle")
                    || s.is_text_subtitle_stream
            })
            .filter_map(Stream::voice)
            .collect();
        let want = lang::choose(chosen, languages, &voices);
        let smaller = match quality {
            Some(q) => Some(self.smaller(id, &sid, &source, q, &want)?),
            None => None,
        };
        let subtitles = source
            .media_streams
            .iter()
            .filter(|s| s.kind.as_deref() == Some("Subtitle"))
            // A smaller copy comes without the subtitles inside the file.
            .filter(|s| s.is_external || (smaller.is_some() && s.is_text_subtitle_stream))
            .map(|s| {
                let ext = match s.codec.as_deref() {
                    Some("ass" | "ssa") => "ass",
                    Some("webvtt" | "vtt") => "vtt",
                    _ => "srt",
                };
                let lang = s.language.clone().unwrap_or_default();
                let name = s.display_title.clone().unwrap_or_default();
                Beside {
                    url: format!(
                        "{base}/Videos/{id}/{sid}/Subtitles/{}/0/Stream.{ext}",
                        s.index
                    ),
                    key: s.key(),
                    first: s.is_default,
                    forced: s.is_forced,
                    name,
                    lang,
                }
            })
            .collect();
        Ok(Playable {
            url: match &smaller {
                Some((url, _)) => format!("{base}{url}"),
                None => format!("{base}/Videos/{id}/stream?static=true&mediaSourceId={sid}"),
            },
            source: sid,
            want,
            subtitles,
            strip,
            chapters,
            file,
            smaller: smaller.map(|s| s.1),
        })
    }

    /// How the server is doing with the copy we watch.
    pub fn work(&self) -> Option<serde_json::Value> {
        let path = format!("/Sessions?deviceId={}", escape(&self.client.device_id));
        let l: Vec<serde_json::Value> = self.client.get(&path).ok()?;
        l.into_iter()
            .map(|mut s| s["TranscodingInfo"].take())
            .find(|t| t.is_object())
    }

    pub fn server_version(&self) -> Option<String> {
        let v: serde_json::Value = self.client.get("/System/Info/Public").ok()?;
        v["Version"].as_str().map(str::to_owned)
    }

    /// Asks the server for a smaller copy, and gives its address.
    fn smaller(
        &self,
        id: &str,
        sid: &str,
        source: &Source,
        q: &Quality,
        want: &Choice,
    ) -> Result<(String, Smaller)> {
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "PascalCase", default)]
        struct Copy {
            transcoding_url: Option<String>,
        }
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "PascalCase", default)]
        struct Answer {
            #[serde(deserialize_with = "or_default")]
            media_sources: Vec<Copy>,
            play_session_id: Option<String>,
        }
        let sounds: Vec<_> = source
            .media_streams
            .iter()
            .filter(|s| s.kind.as_deref() == Some("Audio"))
            .map(|s| {
                let name = s.display_title.clone();
                (
                    s.index,
                    name.unwrap_or_else(|| format!("Track {}", s.index)),
                    s.key(),
                    s.is_default,
                )
            })
            .collect();
        let lang = |k: &str| k.split('|').next().unwrap_or("").to_owned();
        let sound = want
            .audio
            .as_ref()
            .and_then(|w| {
                let same = || sounds.iter().filter(|s| lang(&s.2) == lang(w));
                sounds.iter().find(|s| s.2 == *w).or(same().next())
            })
            .or(sounds.iter().find(|s| s.3))
            .or(sounds.first())
            .map(|s| s.0);
        let mut body = json!({
            "UserId": self.user,
            "MediaSourceId": sid,
            "MaxStreamingBitrate": q.rate,
            "SubtitleStreamIndex": -1,
            "EnableDirectPlay": false,
            "EnableDirectStream": false,
            "EnableTranscoding": true,
            "AllowVideoStreamCopy": false,
            "DeviceProfile": {
                "MaxStreamingBitrate": q.rate,
                "DirectPlayProfiles": [],
                "TranscodingProfiles": [{
                    "Type": "Video", "Context": "Streaming", "Protocol": "hls", "Container": "ts",
                    "VideoCodec": "h264", "AudioCodec": "aac", "MaxAudioChannels": "2",
                }],
                "CodecProfiles": [{
                    "Type": "Video",
                    "Conditions": [{
                        "Condition": "LessThanEqual", "Property": "Width",
                        "Value": q.wide.to_string(), "IsRequired": false,
                    }],
                }],
                "SubtitleProfiles": [],
            },
        });
        if let Some(n) = sound {
            body["AudioStreamIndex"] = json!(n);
        }
        let path = format!("/Items/{}/PlaybackInfo?userId={}", escape(id), self.user);
        let a: Answer = self.client.ask(&path, body)?;
        let url = a.media_sources.into_iter().find_map(|c| c.transcoding_url);
        // The address belongs to our server, whatever the answer says.
        let url = url.filter(|u| u.starts_with('/')).ok_or(Error::NoSmaller)?;
        Ok((
            url,
            Smaller {
                session: a.play_session_id.unwrap_or_default(),
                sounds: sounds.into_iter().map(|s| (s.0, s.1, s.2)).collect(),
                sound,
                drawn: source.media_streams.iter().any(|s| {
                    s.kind.as_deref() == Some("Subtitle")
                        && !s.is_external
                        && !s.is_text_subtitle_stream
                }),
            },
        ))
    }

    /// The sound and subtitles last chosen for a show or film. The server keeps
    /// them, in the place it has for the wishes of apps. Nothing stays here.
    pub fn choice(&self, id: &str) -> Choice {
        self.read_choice(id).unwrap_or_default()
    }

    /// Changes the sound or the subtitles, and leaves the rest as it is.
    pub fn choose(&self, id: &str, audio: bool, key: Option<&str>) -> Result<()> {
        let mut c = self.read_choice(id)?;
        let one = if audio {
            &mut c.audio
        } else {
            &mut c.subtitles
        };
        *one = key.map(str::to_owned);
        self.set_choice(id, &c)
    }

    /// The languages a show comes in, sound and subtitles, as its files call
    /// them. The newest episodes and the next one are asked: a show with 1,000
    /// episodes would take too long.
    pub fn languages(&self, show: &str) -> Result<[Vec<String>; 2]> {
        let mut some = self.list(&format!(
            "/Items?parentId={}&includeItemTypes=Episode&recursive=true&sortBy=DateCreated&sortOrder=Descending&limit=12&fields=MediaSources",
            escape(show)
        ))?;
        if let Ok(Some(next)) = self.next_of(show) {
            some.extend(self.item(&next.id));
        }
        Ok(languages_of(&some))
    }

    pub fn read_choice(&self, id: &str) -> Result<Choice> {
        let all = self.wishes(id)?;
        let get = |k: &str| {
            all["CustomPrefs"][k]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        Ok(Choice {
            audio: get("audio"),
            subtitles: get("subtitles"),
            delay: get("delay").and_then(|d| d.parse().ok()).unwrap_or(0),
        })
    }

    pub fn set_choice(&self, id: &str, c: &Choice) -> Result<()> {
        let mut all = self.wishes(id)?;
        for (k, v) in [("audio", &c.audio), ("subtitles", &c.subtitles)] {
            all["CustomPrefs"][k] = json!(v.as_deref().unwrap_or(""));
        }
        all["CustomPrefs"]["delay"] = json!(c.delay.to_string());
        self.client.tell(&self.wishes_at(id), all)
    }

    fn wishes(&self, id: &str) -> Result<serde_json::Value> {
        self.client.get(&self.wishes_at(id))
    }

    fn wishes_at(&self, id: &str) -> String {
        format!(
            "/DisplayPreferences/{}?userId={}&client=jf-client", // The old working name: a new one would forget every choice made so far.
            escape(id),
            self.user
        )
    }

    /// Opening, credits and whatever else the server knows the times of.
    /// Servers before 10.10 do not have the question: `Gone`.
    pub fn marks(&self, id: &str) -> Result<Vec<Mark>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Marks {
            items: Vec<Mark>,
        }
        let path = format!("/MediaSegments/{}", escape(id));
        self.client.get::<Marks>(&path).map(|m| m.items)
    }

    /// One sheet of small pictures.
    pub fn sheet(&self, id: &str, source: &str, width: u32, sheet: u32) -> Result<Vec<u8>> {
        self.client.bytes(&format!(
            "/Videos/{}/Trickplay/{width}/{sheet}.jpg?mediaSourceId={}",
            escape(id),
            escape(source)
        ))
    }

    /// Keeps the place on the server. `what`: "", "/Progress" or "/Stopped".
    /// `copy` is the session of a smaller copy: the server stops making it
    /// when it hears that we stopped.
    pub fn report(
        &self,
        what: &str,
        id: &str,
        source: &str,
        copy: Option<&str>,
        at: f64,
        paused: bool,
    ) -> Result<()> {
        self.client.tell(
            &format!("/Sessions/Playing{what}"),
            json!({
                "ItemId": id,
                "MediaSourceId": source,
                "PositionTicks": (at * TICKS) as i64,
                "IsPaused": paused,
                "CanSeek": true,
                "PlayMethod": if copy.is_some() { "Transcode" } else { "DirectPlay" },
                "PlaySessionId": copy,
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Item;

    #[test]
    fn finds_the_small_picture_for_a_second() {
        let size = |w: u32| serde_json::json!({"Width": w, "Height": w * 9 / 16, "TileWidth": 10, "TileHeight": 10, "ThumbnailCount": 250, "Interval": 10_000});
        let i: Item = serde_json::from_value(serde_json::json!({
            "Id": "a", "Trickplay": {"0f-AB": {"160": size(160), "320": size(320), "640": size(640)}}
        }))
        .unwrap();
        let s = i.strip("0fab").unwrap();
        assert_eq!(s.width, 320);
        assert_eq!(s.at(0.), (0, 0, 0));
        assert_eq!(s.at(9.9), (0, 0, 0));
        assert_eq!(s.at(125.), (0, 2, 1));
        assert_eq!(s.at(1_000.), (1, 0, 0));
        assert_eq!(s.at(99_999.), (2, 9, 4), "past the last one");
        assert_eq!(i.strip("other"), None);

        // Servers before 10.9 say nothing, and some say null.
        for old in [
            serde_json::json!({}),
            serde_json::json!({"Trickplay": null}),
        ] {
            let i: Item = serde_json::from_value(old).unwrap();
            assert_eq!(i.strip("0fab"), None);
        }
        let broken = serde_json::json!({"Trickplay": {"x": {"320": {"Width": 320}}}});
        let i: Item = serde_json::from_value(broken).unwrap();
        assert_eq!(i.strip("x"), None, "no division by nothing");
    }
}
