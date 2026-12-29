//! A pretend Jellyfin server, for tests and for trying the app without a
//! real one (debug builds only): `kinocta --fake-server 8097`, then open
//! /fake/approve, /fake/expire, /fake/revoke, /fake/off or /fake/on.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use serde_json::json;

pub struct State {
    pub jellyfin: bool,
    pub set_up: bool,
    pub quick_connect: bool,
    /// Requests are accepted but fail, like a server in trouble.
    pub broken: bool,
    /// Makes no smaller copies.
    pub no_smaller: bool,
    pub name: &'static str,
    /// What the computer that signed in last called itself.
    pub device: String,
    code: Option<(String, String, bool)>,
    token: Option<String>,
    count: u32,
    liked: std::collections::BTreeSet<String>,
    /// What apps asked to keep, by show or film.
    wishes: std::collections::HashMap<String, String>,
}

pub struct Fake {
    address: SocketAddr,
    #[cfg(test)]
    state: Arc<Mutex<State>>,
}

impl Fake {
    #[cfg(test)]
    pub fn start() -> Self {
        Self::on("127.0.0.1:0")
    }

    pub fn on(address: &str) -> Self {
        let listener = TcpListener::bind(address).expect("fake server port");
        let address = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(State {
            jellyfin: true,
            set_up: true,
            quick_connect: true,
            broken: false,
            no_smaller: false,
            name: "attic",
            device: String::new(),
            code: None,
            token: None,
            count: 0,
            liked: Default::default(),
            wishes: Default::default(),
        }));
        let shared = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let state = shared.clone();
                std::thread::spawn(move || serve(stream, &state));
            }
        });
        Self {
            address,
            #[cfg(test)]
            state,
        }
    }

    /// Answers the search on the network too, on the same port number.
    #[cfg_attr(test, allow(dead_code))]
    pub fn answer_search(&self) {
        let socket = std::net::UdpSocket::bind(self.address).expect("fake search port");
        let answer = format!(
            r#"{{"Address":"http://{}","Id":"id of attic","Name":"attic"}}"#,
            self.address
        );
        std::thread::spawn(move || loop {
            let mut b = [0; 100];
            if let Ok((_, from)) = socket.recv_from(&mut b) {
                let _ = socket.send_to(answer.as_bytes(), from);
            }
        });
    }

    pub fn address(&self) -> String {
        self.address.to_string()
    }

    #[cfg(test)]
    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    #[cfg(test)]
    pub fn set(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap());
    }

    #[cfg(test)]
    pub fn approve(&self) {
        self.set(State::approve);
    }

    #[cfg(test)]
    pub fn expire(&self) {
        self.set(|s| s.code = None);
    }

    #[cfg(test)]
    pub fn revoke(&self) {
        self.set(|s| s.token = None);
    }
}

impl State {
    #[cfg(test)]
    pub fn kept(&self) -> String {
        self.wishes.values().cloned().collect()
    }

    fn approve(&mut self) {
        if let Some(c) = &mut self.code {
            c.2 = true;
        }
    }

    fn answer(&mut self, path: &str, auth: &str, body: &str) -> (u16, String) {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        match path {
            "/fake/approve" => self.approve(),
            "/fake/expire" => self.code = None,
            "/fake/revoke" => self.token = None,
            "/fake/off" => self.quick_connect = false,
            "/fake/on" => self.quick_connect = true,
            "/fake/break" => self.broken = true,
            "/fake/mend" => self.broken = false,
            _ => return self.jellyfin(path, query, auth, body),
        }
        (200, "\"ok\"".into())
    }

    fn jellyfin(&mut self, path: &str, query: &str, auth: &str, body: &str) -> (u16, String) {
        if !self.jellyfin {
            return (200, "<html>hello</html>".into());
        }
        if self.broken {
            return (503, "{}".into());
        }
        let status = |c: &(String, String, bool)| {
            format!(
                r#"{{"Authenticated":{},"Secret":"{}","Code":"{}"}}"#,
                c.2, c.0, c.1
            )
        };
        let user = r#"{"Id":"u1","Name":"test"}"#;
        if path.starts_with("/Users/Authenticate") {
            let device = auth.split("DeviceId=\"").nth(1).unwrap_or_default();
            self.device = device.split('"').next().unwrap_or_default().into();
        }
        match path {
            "/System/Info/Public" => (
                200,
                format!(
                    r#"{{"ServerName":"{0}","Version":"12.4.0","Id":"id of {0}","StartupWizardCompleted":{1}}}"#,
                    self.name, self.set_up
                ),
            ),
            "/QuickConnect/Enabled" => (200, self.quick_connect.to_string()),
            // The real server refuses clients that do not say who they are.
            "/QuickConnect/Initiate" if self.quick_connect && auth.contains("DeviceId=\"") => {
                self.count += 1;
                let c = (
                    format!("secret{}", self.count),
                    format!("{:06}", 482_916 + self.count),
                    false,
                );
                let s = status(&c);
                self.code = Some(c);
                (200, s)
            }
            "/QuickConnect/Initiate" => (401, "\"off\"".into()),
            "/QuickConnect/Connect" => match &self.code {
                Some(c) if query == format!("secret={}", c.0) => (200, status(c)),
                _ => (404, "\"Unknown secret\"".into()),
            },
            "/Users/AuthenticateWithQuickConnect" => match &self.code {
                Some(c) if c.2 && body.contains(&c.0) => {
                    let token = format!("token{}", self.count);
                    self.token = Some(token.clone());
                    (200, format!(r#"{{"AccessToken":"{token}","User":{user}}}"#))
                }
                _ => (401, "{}".into()),
            },
            "/Users/AuthenticateByName" => {
                let sent: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
                if sent["Username"] != "test" || sent["Pw"] != "open" {
                    return (401, "{}".into());
                }
                self.count += 1;
                let token = format!("token{}", self.count);
                self.token = Some(token.clone());
                (200, format!(r#"{{"AccessToken":"{token}","User":{user}}}"#))
            }
            "/Users/Me" | "/Sessions/Logout" => match &self.token {
                Some(t) if auth.contains(&format!("Token=\"{t}\"")) => {
                    if path == "/Sessions/Logout" {
                        self.token = None;
                        return (204, String::new());
                    }
                    (200, user.into())
                }
                _ => (401, "{}".into()),
            },
            _ => match &self.token {
                Some(t) if auth.contains(&format!("Token=\"{t}\"")) => {
                    self.library(path, query, body)
                }
                _ => (401, "{}".into()),
            },
        }
    }

    /// Two films and one very long show: 20 seasons, 1,112 episodes.
    fn library(&mut self, path: &str, query: &str, body: &str) -> (u16, String) {
        let film = |n: u32| {
            json!({"Id": format!("f{n}"), "Name": format!("Film {n}"), "Type": "Movie",
                "RunTimeTicks": 60_000_000_000u64, "ProductionYear": 1999, "Overview": "A film.",
                "Genres": null, "UserData": {"PlaybackPositionTicks": if n == 1 { 6_000_000_000u64 } else { 0 },
                "Played": false, "Likes": self.liked.contains(&format!("f{n}"))}})
        };
        let show = json!({"Id": "long", "Name": "The long one", "Type": "Series", "ProductionYear": 1999,
            "UserData": {"UnplayedItemCount": 1012, "Played": false, "Likes": self.liked.contains("long")}});
        let episode = |n: u32| {
            json!({"Id": format!("e{n}"), "Name": format!("Part {n}"), "Type": "Episode",
                "SeriesId": "long", "SeasonId": format!("s{}", if n > 1110 { 0 } else { (n - 1) / 57 + 1 }), "SeriesName": "The long one", "RunTimeTicks": 14_400_000_000u64,
                "ParentIndexNumber": if n > 1110 { 0 } else { (n - 1) / 57 + 1 },
                "IndexNumber": if n > 1110 { n - 1110 } else { (n - 1) % 57 + 1 },
                "Overview": "Something happens.", "UserData": {"Played": n <= 100, "PlaybackPositionTicks": 0}})
        };
        let list = |l: Vec<serde_json::Value>| (200, json!({ "Items": l }).to_string());
        match path {
            "/UserItems/Resume" => list(vec![film(1)]),
            "/Shows/NextUp" => list(vec![episode(101)]),
            "/Items/Latest" if query.contains("Types=Episode") => (200, json!([show]).to_string()),
            "/Items/Latest" => (200, json!([film(2)]).to_string()),
            "/Items" if query.contains("filters=Likes") => list(
                self.liked
                    .iter()
                    .map(|id| match id.strip_prefix('f') {
                        Some(n) => film(n.parse().unwrap()),
                        None => show.clone(),
                    })
                    .collect(),
            ),
            "/Items" if query.contains("personIds=p1") => match query.contains("Types=Episode") {
                true => list(vec![episode(7)]),
                false => list(vec![film(2)]),
            },
            "/Items/p1" | "/Items/c1" => (200, json!({"Id": &path[7..], "Overview": "Known."}).to_string()),
            "/Items" if query.contains("Types=BoxSet") => list(vec![json!({"Id": "c1", "Name": "The films", "Type": "BoxSet"})]),
            "/Items" if query.contains("parentId=c1") => list(vec![film(1), film(2)]),
            "/Items" if query.contains("parentId=long") => {
                let mut e = episode(1112);
                let stream = |kind: &str, l: &str| json!({"Type": kind, "Index": 1, "Language": l});
                e["MediaSources"] = json!([{"Id": "e", "MediaStreams": [stream("Audio", "jpn"), stream("Audio", "eng"),
                    stream("Audio", "en"), stream("Audio", "und"), stream("Subtitle", "eng")]}]);
                list(vec![e])
            }
            "/Items" if query.contains("searchTerm") => list(vec![film(2)]),
            "/Items" if query.contains("Types=Movie") => list(vec![film(1), film(2)]),
            "/Items" => list(vec![show]),
            "/Shows/long/Episodes" => list((1..=1112).map(episode).collect()),
            "/Shows/long/Seasons" => list(
                (0..=20)
                    .map(|n| {
                        json!({"Id": format!("s{n}"), "Name": format!("Season {n}"), "Type": "Season",
                            "SeriesId": "long", "SeriesName": "The long one", "IndexNumber": n,
                            "UserData": {"Likes": self.liked.contains(&format!("s{n}"))}})
                    })
                    .collect(),
            ),
            _ if path.starts_with("/DisplayPreferences/") => {
                if !body.is_empty() {
                    self.wishes.insert(path.to_owned(), body.to_owned());
                }
                let none = r#"{"CustomPrefs":{"theirs":"1"}}"#.to_owned();
                (200, self.wishes.get(path).cloned().unwrap_or(none))
            }
            "/Items/long" => {
                let mut s = show;
                s["People"] = json!([{"Id": "p1", "Name": "Ann Actor", "Role": "Bo", "Type": "Actor"}]);
                (200, s.to_string())
            }
            "/Items/f1" => (200, film(1).to_string()),
            "/Items/f2" => {
                let mut f = film(2);
                f["People"] = json!([{"Id": "p1", "Name": "Ann Actor", "Role": "Bo", "Type": "Actor"}]);
                let sound = |n: i64, l: &str| json!({"Type": "Audio", "Index": n, "Language": l, "DisplayTitle": l, "IsDefault": n == 1});
                f["MediaSources"] = json!([{"Id": "f2", "MediaStreams": [sound(1, "eng"), sound(2, "jpn"),
                    {"Type": "Subtitle", "Index": 3, "Codec": "subrip", "IsTextSubtitleStream": true, "IsDefault": true,
                        "Language": "eng", "Title": "Full", "DisplayTitle": "Full - English"},
                    {"Type": "Subtitle", "Index": 4, "Codec": "PGSSUB", "IsTextSubtitleStream": false}]}]);
                (200, f.to_string())
            }
            "/Sessions" if query.contains("deviceId=") => (
                200,
                json!([{"Id": "other"}, {"TranscodingInfo": {"VideoCodec": "h264", "Framerate": 90.0}}])
                    .to_string(),
            ),
            "/Items/f2/PlaybackInfo" if self.no_smaller => {
                (200, json!({"MediaSources": [{"Id": "f2"}], "PlaySessionId": "p1"}).to_string())
            }
            "/Items/f2/PlaybackInfo" => {
                let b: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
                let url = format!("/videos/f2/master.m3u8?rate={}&sound={}", b["MaxStreamingBitrate"], b["AudioStreamIndex"]);
                (200, json!({"MediaSources": [{"Id": "f2", "TranscodingUrl": url}], "PlaySessionId": "p1"}).to_string())
            }
            _ => {
                let id = path
                    .trim_start_matches("/UserItems/")
                    .trim_end_matches("/Rating");
                if path.ends_with("/Rating") {
                    match query.contains("likes=true") {
                        true => self.liked.insert(id.to_owned()),
                        false => self.liked.remove(id),
                    };
                    return (200, "{}".into());
                }
                (404, "{}".into())
            }
        }
    }
}

fn serve(stream: TcpStream, state: &Mutex<State>) -> Option<()> {
    let mut r = BufReader::new(stream);
    let mut line = String::new();
    r.read_line(&mut line).ok()?;
    let path = line.split(' ').nth(1)?.to_owned();
    let (mut auth, mut length) = (String::new(), 0);
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).ok()? == 0 || h.trim().is_empty() {
            break;
        }
        let (k, v) = h.split_once(':')?;
        match k.to_lowercase().as_str() {
            "authorization" => auth = v.trim().into(),
            "content-length" => length = v.trim().parse().ok()?,
            _ => {}
        }
    }
    let mut body = vec![0; length];
    r.read_exact(&mut body).ok()?;
    let (code, text) = state
        .lock()
        .unwrap()
        .answer(&path, &auth, &String::from_utf8_lossy(&body));
    let mut s = r.into_inner();
    write!(
        s,
        "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    )
    .ok()
}
