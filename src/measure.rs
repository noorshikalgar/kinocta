//! How fast is the server, for the longest show? Debug builds only:
//! `kinocta --measure`. Uses the saved sign-in, only reads, saves nothing.

use std::time::Instant;

use serde_json::Value;

use crate::api::Client;
use crate::session::Store;

const TIMES: usize = 4;

/// Asks a few times. The first is told apart: the server may not be warm yet.
fn time(client: &Client, what: &str, path: &str) -> Value {
    let mut ms = vec![];
    let mut last = Ok((Value::Null, 0));
    for _ in 0..TIMES {
        let start = Instant::now();
        last = client.raw(path).map(|b| {
            let n = b.len();
            (serde_json::from_slice(&b).unwrap_or(Value::Null), n)
        });
        ms.push(start.elapsed().as_millis());
    }
    let first = ms.remove(0);
    ms.sort();
    match last {
        Ok((v, bytes)) => {
            let n = v["Items"].as_array().map_or(0, Vec::len);
            println!(
                "{what:<44} first {first:>5} ms  then {:>5} ms  {n:>5} items {:>7} KB",
                ms[ms.len() / 2],
                bytes / 1024
            );
            v
        }
        Err(e) => {
            println!("{what:<44} {e:?} after {first} ms");
            Value::Null
        }
    }
}

pub fn run() {
    let Some((session, client)) = Store::open().load() else {
        println!("Sign in with the app first.");
        return;
    };
    let u = &session.user.id;
    println!(
        "Jellyfin {}, built {}",
        session.server.version,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
    let few = "EnableImageTypes=Primary&ImageTypeLimit=1&EnableTotalRecordCount=false";
    let list = "IncludeItemTypes=Series&Recursive=true&SortBy=SortName";
    time(
        &client,
        "all shows, few details",
        &format!("/Items?userId={u}&{list}&{few}"),
    );
    let shows = time(
        &client,
        "all shows, with episode count",
        &format!("/Items?userId={u}&{list}&{few}&Fields=RecursiveItemCount"),
    );
    let mut all: Vec<_> = shows["Items"].as_array().cloned().unwrap_or_default();
    all.sort_by_key(|s| std::cmp::Reverse(s["RecursiveItemCount"].as_i64().unwrap_or(0)));
    for s in all.iter().take(3) {
        println!("   {} {}", s["RecursiveItemCount"], s["Name"]);
    }
    let Some(id) = all.first().and_then(|s| s["Id"].as_str()) else {
        println!("No shows visible to this user.");
        return;
    };
    time(&client, "show itself", &format!("/Items/{id}?userId={u}"));
    let seasons = time(
        &client,
        "its seasons",
        &format!("/Shows/{id}/Seasons?userId={u}&{few}"),
    );
    time(
        &client,
        "next episode to watch",
        &format!("/Shows/NextUp?userId={u}&seriesId={id}&{few}"),
    );
    let seasons = seasons["Items"].as_array().cloned().unwrap_or_default();
    let (mut big, mut most) = (String::new(), 0);
    for s in &seasons {
        let n = s["UserData"]["UnplayedItemCount"].as_u64().unwrap_or(0) as usize;
        if n > most {
            (big, most) = (s["Id"].as_str().unwrap_or("").to_owned(), n);
        }
    }
    println!("Biggest season, four ways to ask:");
    time(
        &client,
        "A Shows/Episodes, one season, few details",
        &format!("/Shows/{id}/Episodes?userId={u}&seasonId={big}&{few}"),
    );
    time(
        &client,
        "B Items inside the season, few details",
        &format!("/Items?userId={u}&ParentId={big}&SortBy=IndexNumber&{few}"),
    );
    time(
        &client,
        "C like B, with the story text",
        &format!("/Items?userId={u}&ParentId={big}&SortBy=IndexNumber&{few}&Fields=Overview"),
    );
    println!("The whole show:");
    time(
        &client,
        "D every episode, few details",
        &format!("/Shows/{id}/Episodes?userId={u}&{few}"),
    );
    time(&client, "E every episode, full file details", &format!("/Shows/{id}/Episodes?userId={u}&Fields=Overview,MediaStreams,MediaSources,Chapters,Trickplay,People"));
}

/// Which pictures are missing? `kinocta --pictures`. Only reads.
pub fn pictures() {
    use crate::library::{Item, Kind, Library, Shape};
    let Some((session, client)) = Store::open().load() else {
        println!("Sign in with the app first.");
        return;
    };
    let l = Library {
        client: client.clone(),
        user: session.user.id,
    };
    let check = |name: &str, items: &[Item], shape: Shape, every: usize| {
        let none: Vec<_> = items
            .iter()
            .filter(|i| i.picture(shape).is_none())
            .collect();
        println!(
            "{name}: {} items, {} without a picture",
            items.len(),
            none.len()
        );
        for i in none.iter().take(4) {
            println!("   none: {} {}", i.code(), i.name);
        }
        let start = Instant::now();
        let mut slow = (0, String::new());
        for i in items.iter().step_by(every).take(24) {
            if let Some(p) = i.picture(shape) {
                let t = Instant::now();
                if let Err(e) = client.bytes(&p) {
                    println!("   {e:?}: {} {}", i.code(), i.name);
                }
                let ms = t.elapsed().as_millis();
                if ms > slow.0 {
                    slow = (ms, i.name.clone());
                }
            }
        }
        println!(
            "   sample took {} ms, slowest {} ms {}",
            start.elapsed().as_millis(),
            slow.0,
            slow.1
        );
    };
    // A poster is tall. A wide one is a frame of the video.
    for kind in ["Movie", "Series"] {
        let path = format!(
            "/Items?userId={}&recursive=true&includeItemTypes={kind}&fields=PrimaryImageAspectRatio",
            l.user
        );
        let Ok(all) = l.client.get::<serde_json::Value>(&path) else {
            println!("{kind}: no answer");
            continue;
        };
        let all = all["Items"].as_array().cloned().unwrap_or_default();
        let shape = |i: &serde_json::Value| i["PrimaryImageAspectRatio"].as_f64();
        let known = all.iter().filter(|i| shape(i).is_some()).count();
        println!("{kind}: {} items, shape known for {known}", all.len());
        for i in all.iter().filter(|i| shape(i).is_some_and(|r| r > 1.)) {
            println!("   wide poster: {}", i["Name"]);
        }
    }
    let films = l.all(Kind::Movie).unwrap_or_default();
    let shows = l.all(Kind::Series).unwrap_or_default();
    check("film posters", &films, Shape::Poster, 1 + films.len() / 24);
    check("show posters", &shows, Shape::Poster, 1 + shows.len() / 24);
    check(
        "film backdrops",
        &films,
        Shape::Backdrop,
        1 + films.len() / 6,
    );
    let mut all = vec![];
    for s in &shows {
        let e = l.episodes(&s.id).unwrap_or_default();
        let none = e.iter().filter(|e| !e.has_still()).count();
        if none > 0 {
            println!(
                "   {}: {none} of {} episodes have no picture of their own",
                s.name,
                e.len()
            );
        }
        all.extend(e);
    }
    check("episode stills", &all, Shape::Still, 1 + all.len() / 24);
}

fn library() -> Option<crate::library::Library> {
    let Some((session, client)) = Store::open().load() else {
        println!("Sign in with the app first.");
        return None;
    };
    Some(crate::library::Library {
        client,
        user: session.user.id,
    })
}

/// After a test walk: takes the places away that it left in watched episodes
/// of one show, or in one film.
pub fn tidy(show: &str) {
    let Some(l) = library() else { return };
    let found = l.search(show).unwrap_or_default();
    let Some(s) = found.iter().find(|i| i.name.eq_ignore_ascii_case(show)) else {
        return println!("no such show");
    };
    let _ = l.set_choice(&s.id, &Default::default());
    if s.kind == crate::library::Kind::Movie {
        let path = format!("/UserItems/{}/UserData?userId={}", s.id, l.user);
        let body = serde_json::json!({"PlaybackPositionTicks": 0, "Played": s.user_data.played});
        return println!("{} {:?}", s.name, l.client.tell(&path, body));
    }
    for e in l.episodes(&s.id).unwrap_or_default() {
        if e.user_data.played && e.position() > 0. {
            let path = format!("/UserItems/{}/UserData?userId={}", e.id, l.user);
            let body = serde_json::json!({"PlaybackPositionTicks": 0, "Played": true});
            println!("{} {:?}", e.code(), l.client.tell(&path, body));
        }
    }
}

/// A few films with subtitles, to try the player with.
pub fn subtitled() {
    let Some(l) = library() else { return };
    let path = format!(
        "/Items?userId={}&hasSubtitles=true&includeItemTypes=Movie&recursive=true&limit=12&fields=MediaSources",
        l.user
    );
    match l.client.get::<serde_json::Value>(&path) {
        Ok(v) => {
            for i in v["Items"].as_array().into_iter().flatten() {
                let subs: Vec<_> = i["MediaSources"][0]["MediaStreams"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|s| s["Type"] == "Subtitle")
                    .map(|s| {
                        format!(
                            "{} {} external {}",
                            s["Codec"], s["Language"], s["IsExternal"]
                        )
                    })
                    .take(3)
                    .collect();
                println!("{} played {} {subs:?}", i["Name"], i["UserData"]["Played"]);
            }
        }
        Err(e) => println!("{e:?}"),
    }
}

/// What the server tells about this computer right now. Only reads.
pub fn session() {
    let Some((_, client)) = Store::open().load() else {
        println!("Sign in with the app first.");
        return;
    };
    let path = format!("/Sessions?deviceId={}", client.device_id);
    match client.get::<Vec<Value>>(&path) {
        Ok(l) => {
            println!("{} session(s) of this computer", l.len());
            for s in &l {
                println!("playing: {}", s["NowPlayingItem"].is_object());
                println!("copy: {}", s["TranscodingInfo"]);
            }
        }
        Err(e) => println!("{e:?}"),
    }
}

/// Whether the server gives this person collections, and in which way. Only
/// reads, and prints numbers, no names.
pub fn collections() {
    let Some(l) = library() else { return };
    let ask = |what: &str, path: &str| -> Option<Value> {
        let path = format!("{path}userId={}", l.user);
        match l.client.get::<Value>(&path) {
            Ok(v) => {
                let n = v["Items"].as_array().map_or(0, Vec::len);
                println!("{what}: {n}");
                Some(v)
            }
            Err(e) => {
                println!("{what}: {e:?}");
                None
            }
        }
    };
    match l.collections() {
        Ok(all) => {
            println!("as the app asks: {}", all.len());
            for c in all.iter().take(5) {
                let n = l.collection(&c.id).map(|l| l.len());
                println!("  one of them, {:?}: {n:?} inside", c.kind);
            }
        }
        Err(e) => println!("as the app asks: {e:?}"),
    }
    ask(
        "BoxSet, plain",
        "/Items?includeItemTypes=BoxSet&recursive=true&",
    );
    ask(
        "Playlist",
        "/Items?includeItemTypes=Playlist&recursive=true&",
    );
    let Some(views) = ask("libraries", "/UserViews?") else {
        return;
    };
    for v in views["Items"].as_array().into_iter().flatten() {
        let id = v["Id"].as_str().unwrap_or_default();
        println!("- library of {}", v["CollectionType"]);
        ask("  things in it", &format!("/Items?parentId={id}&"));
        let sets = format!("/Items?parentId={id}&includeItemTypes=BoxSet&recursive=true&");
        ask("  collections in it", &sets);
    }
}

/// How many films and episodes have chapters, and in how many languages they
/// come. Only reads, and prints numbers, no names.
pub fn chapters() {
    let Some(l) = library() else { return };
    for kind in ["Movie", "Episode"] {
        let path = format!(
            "/Items?userId={}&includeItemTypes={kind}&recursive=true&sortBy=Random&limit=100&fields=Chapters,MediaStreams",
            l.user
        );
        let v = match l.client.get::<Value>(&path) {
            Ok(v) => v,
            Err(e) => {
                println!("{kind}: {e:?}");
                continue;
            }
        };
        let all = v["Items"].as_array().cloned().unwrap_or_default();
        let many = |i: &&Value| i["Chapters"].as_array().map_or(0, Vec::len) > 1;
        let sounds = |i: &&Value| {
            let l = i["MediaStreams"].as_array().cloned().unwrap_or_default();
            l.iter().filter(|s| s["Type"] == "Audio").count() > 1
        };
        println!(
            "{kind}: {} asked, {} with chapters, {} with more than one sound track",
            all.len(),
            all.iter().filter(many).count(),
            all.iter().filter(sounds).count()
        );
        // The list may leave chapters out: ask for some one by one.
        let mut one = 0;
        for i in all.iter().take(20) {
            let id = i["Id"].as_str().unwrap_or_default();
            let i = l
                .client
                .get::<Value>(&format!("/Items/{id}?userId={}", l.user));
            one += usize::from(i.is_ok_and(|i| many(&&i)));
        }
        println!("  of the first 20, asked one by one: {one} with chapters");
    }
}

/// Which episodes and films have marks for the opening and the credits, among
/// those somebody is likely to watch next. Only reads.
pub fn marks() {
    use crate::library::Kind;
    let Some(l) = library() else { return };
    let mut all = l.resume().unwrap_or_default();
    all.extend(l.next_up().unwrap_or_default());
    all.extend(l.newest(Kind::Episode).unwrap_or_default());
    let any = format!(
        "/Items?userId={}&includeItemTypes=Episode&recursive=true&sortBy=Random&limit=60",
        l.user
    );
    all.extend(
        l.client
            .get::<Value>(&any)
            .ok()
            .and_then(|v| serde_json::from_value::<Vec<_>>(v["Items"].clone()).ok())
            .unwrap_or_default(),
    );
    all.retain(|i: &crate::library::Item| matches!(i.kind, Kind::Movie | Kind::Episode));
    println!("server {:?}, asking for {}", l.server_version(), all.len());
    // The first answer as it came, in case its shape changed.
    if let Some(i) = all.first() {
        let raw = l.client.raw(&format!("/MediaSegments/{}", i.id));
        println!(
            "{:?}",
            raw.map(|b| String::from_utf8_lossy(&b).into_owned())
        );
    }
    let (mut with, mut failed) = (0, 0);
    for i in &all {
        match l.client.get::<Value>(&format!("/MediaSegments/{}", i.id)) {
            Ok(v) => {
                let list = v["Items"].as_array().cloned().unwrap_or_default();
                with += usize::from(!list.is_empty());
                let kinds: Vec<_> = list
                    .iter()
                    .map(|m| {
                        let s = |k: &str| m[k].as_i64().unwrap_or(-1) / 10_000_000;
                        format!("{} {}-{}", m["Type"], s("StartTicks"), s("EndTicks"))
                    })
                    .collect();
                if !kinds.is_empty() {
                    println!("{} {}: {}", i.title(), i.code(), kinds.join(", "));
                }
            }
            Err(e) => {
                failed += 1;
                println!("{} {}: {e:?}", i.title(), i.code());
            }
        }
    }
    println!(
        "with marks {with}, failed {failed}, without {}",
        all.len() - with - failed
    );
}

/// Does the server make smaller copies, and has it seek pictures? Asks for the
/// start of one film and stops the copy again. Reports no place in it.
pub fn smaller() {
    use crate::library::{Choice, Library, QUALITIES};
    let Some((session, client)) = Store::open().load() else {
        println!("Sign in with the app first.");
        return;
    };
    let user = session.user.id;
    let l = Library {
        client: client.clone(),
        user: user.clone(),
    };
    let films = client
        .raw(&format!("/Items?userId={user}&includeItemTypes=Movie&recursive=true&limit=40&fields=Trickplay&sortBy=DateCreated&sortOrder=Descending"))
        .unwrap_or_default();
    let films: Value = serde_json::from_slice(&films).unwrap_or_default();
    let films = films["Items"].as_array().cloned().unwrap_or_default();
    let with = films
        .iter()
        .filter(|f| f["Trickplay"].as_object().is_some_and(|t| !t.is_empty()))
        .count();
    println!("seek pictures: {with} of the {} newest films", films.len());
    let Some(id) = films.first().and_then(|f| f["Id"].as_str()) else {
        return;
    };
    for (n, q) in QUALITIES.iter().enumerate().skip(1) {
        let start = Instant::now();
        let p = match l.playable(id, n, &Choice::default(), &Default::default()) {
            Ok(p) => p,
            Err(e) => {
                println!("{}: {e:?}", q.name);
                continue;
            }
        };
        let get = |url: &str| client.raw(url.strip_prefix(&client.url).unwrap_or(url));
        let text = |url: &str| get(url).map(|b| String::from_utf8_lossy(&b).into_owned());
        let next = |url: &str, list: &str| {
            let line = list.lines().find(|l| !l.is_empty() && !l.starts_with('#'));
            line.map(|l| {
                format!(
                    "{}/{l}",
                    url.split('?').next().unwrap().rsplit_once('/').unwrap().0
                )
            })
        };
        let master = text(&p.url).unwrap_or_default();
        let size = master
            .split("RESOLUTION=")
            .nth(1)
            .and_then(|s| s.split([',', '\n']).next());
        let main = next(&p.url, &master).unwrap_or_default();
        let part = next(&main, &text(&main).unwrap_or_default()).unwrap_or_default();
        let bytes = get(&part).map(|b| b.len());
        let s = p.smaller.unwrap_or_default();
        println!(
            "{}: picture {}, first part {bytes:?} bytes after {} ms, {} sounds, {} subtitles",
            q.name,
            size.unwrap_or("?"),
            start.elapsed().as_millis(),
            s.sounds.len(),
            p.subtitles.len()
        );
        let _ = client.take_back(&format!(
            "/Videos/ActiveEncodings?deviceId={}&playSessionId={}",
            client.device_id, s.session
        ));
    }
}
