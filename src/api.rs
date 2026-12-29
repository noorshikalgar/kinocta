//! Talking to a Jellyfin server. Every call blocks: run them on the
//! background executor, never on the interface thread.

use std::sync::OnceLock;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use ureq::ResponseExt;

use crate::debug;

const PUBLIC_INFO: &str = "/System/Info/Public";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nothing answered at this address.
    NoAnswer,
    /// Something answered, but it is not Jellyfin.
    NotJellyfin,
    /// The server's certificate is not trusted by this computer.
    Certificate,
    /// The server was installed but its first setup is not finished.
    NotSetUp,
    /// The token or request is no longer accepted.
    Denied,
    /// The thing asked for does not exist (any more).
    Gone,
    /// The server will not make a smaller copy of a film for this account.
    NoSmaller,
    /// The server answered with an error of its own.
    Server(u16),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    /// Without a slash at the end. May have a path, like `https://x.net/jellyfin`.
    pub url: String,
    pub name: String,
    pub version: String,
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    #[serde(alias = "Id")]
    pub id: String,
    #[serde(alias = "Name")]
    pub name: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct QuickConnect {
    pub secret: String,
    pub code: String,
    #[serde(default)]
    pub authenticated: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SignIn {
    access_token: String,
    user: User,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PublicInfo {
    server_name: Option<String>,
    version: Option<String>,
    id: Option<String>,
    startup_wizard_completed: Option<bool>,
}

/// The newest version people can download, as "1.2.3". Asks GitHub, not the
/// server, and says nothing about the person or what they watch.
pub fn newest_version() -> Result<String> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
    }
    let address = "https://api.github.com/repos/noorshikalgar/kinocta/releases/latest";
    #[cfg(debug_assertions)]
    let address = &std::env::var("KINOCTA_RELEASES").unwrap_or(address.into());
    let r = agent().get(address).header("User-Agent", "Kinocta").call();
    read::<Release>(r).map(|r| r.tag_name.trim_start_matches('v').to_owned())
}

/// Is the version `a` newer than `b`?
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u32> { v.split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    parts(a) > parts(b)
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(4)))
            .timeout_global(Some(Duration::from_secs(15)))
            .tls_config(tls)
            .build()
            .into()
    })
}

/// One server, and who we are to it.
#[derive(Clone)]
pub struct Client {
    pub url: String,
    pub device_id: String,
    token: Option<String>,
}

impl Client {
    pub fn new(url: &str, device_id: &str, token: Option<String>) -> Self {
        Self {
            url: url.trim_end_matches('/').to_owned(),
            device_id: device_id.to_owned(),
            token,
        }
    }

    /// Also goes to the video player, which asks for the file itself.
    pub fn authorization(&self) -> String {
        let device = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "Desktop".into());
        let mut s = format!(
            "MediaBrowser Client=\"{}\", Device=\"{}\", DeviceId=\"{}\", Version=\"{}\"",
            escape(crate::APP_NAME),
            escape(&device),
            escape(&self.device_id),
            env!("CARGO_PKG_VERSION"),
        );
        if let Some(t) = &self.token {
            s.push_str(&format!(", Token=\"{}\"", escape(t)));
        }
        s
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        debug::watched("GET", path, || {
            let r = agent()
                .get(format!("{}{path}", self.url))
                .header("Authorization", self.authorization())
                .call();
            read(r)
        })
    }

    #[cfg(debug_assertions)]
    pub fn raw(&self, path: &str) -> Result<Vec<u8>> {
        agent()
            .get(format!("{}{path}", self.url))
            .header("Authorization", self.authorization())
            .config()
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .call()
            .map_err(why)?
            .body_mut()
            .with_config()
            .limit(200 << 20)
            .read_to_vec()
            .map_err(why)
    }

    fn post(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> std::result::Result<Response, ureq::Error> {
        agent()
            .post(format!("{}{path}", self.url))
            .header("Authorization", self.authorization())
            .send_json(body)
    }

    /// Tells the server something. Its answer does not matter.
    pub fn tell(&self, path: &str, body: serde_json::Value) -> Result<()> {
        debug::watched("POST", path, || {
            self.post(path, body).map(|_| ()).map_err(why)
        })
    }

    pub fn ask<T: DeserializeOwned>(&self, path: &str, body: serde_json::Value) -> Result<T> {
        debug::watched("POST", path, || read(self.post(path, body)))
    }

    pub fn take_back(&self, path: &str) -> Result<()> {
        debug::watched("DELETE", path, || {
            agent()
                .delete(format!("{}{path}", self.url))
                .header("Authorization", self.authorization())
                .call()
                .map(|_| ())
                .map_err(why)
        })
    }

    pub fn bytes(&self, path: &str) -> Result<Vec<u8>> {
        debug::watched("GET", path, || {
            agent()
                .get(format!("{}{path}", self.url))
                .header("Authorization", self.authorization())
                .call()
                .map_err(why)?
                .body_mut()
                .with_config()
                .limit(30 << 20)
                .read_to_vec()
                .map_err(why)
        })
    }

    pub fn quick_connect_enabled(&self) -> Result<bool> {
        self.get("/QuickConnect/Enabled")
    }

    pub fn quick_connect_start(&self) -> Result<QuickConnect> {
        self.ask("/QuickConnect/Initiate", serde_json::json!({}))
    }

    /// Has somebody typed the code yet? `Gone` when it ran out (10 minutes).
    pub fn quick_connect_check(&self, secret: &str) -> Result<bool> {
        self.get::<QuickConnect>(&format!("/QuickConnect/Connect?secret={}", escape(secret)))
            .map(|q| q.authenticated)
    }

    /// Trades an approved code for a token.
    pub fn quick_connect_finish(&self, secret: &str) -> Result<(String, User)> {
        let body = serde_json::json!({ "Secret": secret });
        self.ask::<SignIn>("/Users/AuthenticateWithQuickConnect", body)
            .map(|s| (s.access_token, s.user))
    }

    /// Name and password. The password is sent once and kept nowhere.
    pub fn sign_in(&self, name: &str, password: &str) -> Result<(String, User)> {
        let body = serde_json::json!({ "Username": name, "Pw": password });
        self.ask::<SignIn>("/Users/AuthenticateByName", body)
            .map(|s| (s.access_token, s.user))
    }

    /// Who the token belongs to. `Denied` when it was taken back.
    pub fn me(&self) -> Result<User> {
        self.get("/Users/Me")
    }

    /// Tells the server to forget the token.
    pub fn sign_out(&self) -> Result<()> {
        self.post("/Sessions/Logout", serde_json::json!({}))
            .map(|_| ())
            .map_err(why)
    }
}

type Response = ureq::http::Response<ureq::Body>;

fn read<T: DeserializeOwned>(r: std::result::Result<Response, ureq::Error>) -> Result<T> {
    r.map_err(why)?
        .body_mut()
        .read_json()
        .map_err(|_| Error::NotJellyfin)
}

fn why(e: ureq::Error) -> Error {
    match e {
        ureq::Error::StatusCode(401 | 403) => Error::Denied,
        ureq::Error::StatusCode(404) => Error::Gone,
        ureq::Error::StatusCode(n) => Error::Server(n),
        ureq::Error::Rustls(rustls_error) => tls(&rustls_error.to_string()),
        ureq::Error::Io(io) => tls(&io.to_string()),
        _ => Error::NoAnswer,
    }
}

fn tls(message: &str) -> Error {
    if message.to_lowercase().contains("certificate") {
        Error::Certificate
    } else {
        Error::NoAnswer
    }
}

pub fn escape(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The addresses to try for what a person typed or pasted, best first.
pub fn candidates(typed: &str) -> Vec<String> {
    // An address copied from the browser: cut the page off.
    let s = typed.trim().split(['#', '?']).next().unwrap_or("");
    let s = s.trim_end_matches("index.html").trim_end_matches('/');
    let s = s.strip_suffix("/web").unwrap_or(s).trim_end_matches('/');
    let lower = s.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let rest = &s[s.find("//").unwrap() + 2..];
        return match rest.is_empty() || rest.contains(char::is_whitespace) {
            true => vec![],
            false => vec![s.to_owned()],
        };
    }
    if s.is_empty() || s.ends_with(':') || s.contains("://") || s.contains(char::is_whitespace) {
        return vec![];
    }
    let (host, path) = s.split_at(s.find('/').unwrap_or(s.len()));
    let port = host
        .rsplit_once(':')
        .filter(|(h, p)| {
            !p.is_empty()
                && p.bytes().all(|b| b.is_ascii_digit())
                && (!h.contains(':') || h.ends_with(']'))
        })
        .map(|(_, p)| p);
    if let Some(p) = port {
        let secure_first = p == "443" || p == "8920";
        let (a, b) = if secure_first {
            ("https", "http")
        } else {
            ("http", "https")
        };
        return vec![format!("{a}://{s}"), format!("{b}://{s}")];
    }
    let at_home = host.parse::<std::net::IpAddr>().is_ok()
        || host.starts_with('[')
        || !host.contains('.')
        || host.ends_with(".local")
        || host.ends_with(".lan");
    let secure = format!("https://{s}");
    let own_port = format!("http://{host}:8096{path}");
    let plain = format!("http://{s}");
    match at_home {
        true => vec![own_port, secure, plain],
        false => vec![secure, own_port, plain],
    }
}

/// Finds the server behind what a person typed. All candidates are asked at
/// the same time, the best one that answers wins.
pub fn find(typed: &str) -> Result<Server> {
    let waiting: Vec<_> = candidates(typed)
        .into_iter()
        .map(|url| {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || tx.send(public_info(&url)));
            rx
        })
        .collect();
    let mut worst = Error::NoAnswer;
    for rx in waiting {
        match rx.recv().unwrap_or(Err(Error::NoAnswer)) {
            Ok(s) => return Ok(s),
            Err(Error::NoAnswer) => {}
            // Say the most useful thing: a certificate problem before "not Jellyfin".
            Err(e) if worst != Error::Certificate && worst != Error::NotSetUp => worst = e,
            Err(_) => {}
        }
    }
    Err(worst)
}

fn public_info(url: &str) -> Result<Server> {
    let mut r = agent()
        .get(format!("{url}{PUBLIC_INFO}"))
        .call()
        .map_err(|e| match why(e) {
            Error::Denied | Error::Gone => Error::NotJellyfin,
            e => e,
        })?;
    // Follow the server when it sent us on, for example from http to https.
    let end = r.get_uri().to_string();
    let base = end.strip_suffix(PUBLIC_INFO).unwrap_or(url).to_owned();
    let info: PublicInfo = r.body_mut().read_json().map_err(|_| Error::NotJellyfin)?;
    let (Some(id), Some(version)) = (info.id, info.version) else {
        return Err(Error::NotJellyfin);
    };
    if info.startup_wizard_completed == Some(false) {
        return Err(Error::NotSetUp);
    }
    Ok(Server {
        url: base,
        name: info
            .server_name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Jellyfin".into()),
        version,
        id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fake;

    #[test]
    fn typed_addresses() {
        for (typed, want) in [
            (
                "192.168.1.20",
                vec![
                    "http://192.168.1.20:8096",
                    "https://192.168.1.20",
                    "http://192.168.1.20",
                ],
            ),
            (
                "films.example.net",
                vec![
                    "https://films.example.net",
                    "http://films.example.net:8096",
                    "http://films.example.net",
                ],
            ),
            (
                "example.net/jellyfin/",
                vec![
                    "https://example.net/jellyfin",
                    "http://example.net:8096/jellyfin",
                    "http://example.net/jellyfin",
                ],
            ),
            (
                "attic:8096",
                vec!["http://attic:8096", "https://attic:8096"],
            ),
            ("attic:443", vec!["https://attic:443", "http://attic:443"]),
            (
                "[::1]:8096",
                vec!["http://[::1]:8096", "https://[::1]:8096"],
            ),
            (
                " http://attic:8096/web/index.html#/home ",
                vec!["http://attic:8096"],
            ),
            (
                "https://example.net/jelly/web/#/home?x=1",
                vec!["https://example.net/jelly"],
            ),
            ("", vec![]),
            ("two words", vec![]),
            ("ftp://attic", vec![]),
            ("http://", vec![]),
        ] {
            assert_eq!(candidates(typed), want, "{typed}");
        }
    }

    #[test]
    fn signs_in_with_a_code() {
        let fake = Fake::start();
        let server = find(&fake.address()).unwrap();
        assert_eq!(
            (server.name.as_str(), server.url.as_str()),
            ("attic", fake.url().as_str())
        );
        let c = Client::new(&server.url, "dev-1", None);
        assert!(c.quick_connect_enabled().unwrap());
        let q = c.quick_connect_start().unwrap();
        assert_eq!(q.code.len(), 6);
        assert!(!c.quick_connect_check(&q.secret).unwrap());
        assert_eq!(
            c.quick_connect_finish(&q.secret).unwrap_err(),
            Error::Denied
        );
        fake.approve();
        assert!(c.quick_connect_check(&q.secret).unwrap());
        let (token, user) = c.quick_connect_finish(&q.secret).unwrap();
        let c = Client::new(&server.url, "dev-1", Some(token));
        assert_eq!(c.me().unwrap(), user);
        c.sign_out().unwrap();
        assert_eq!(c.me().unwrap_err(), Error::Denied);
    }

    #[test]
    fn says_what_is_wrong() {
        let fake = Fake::start();
        let c = Client::new(&fake.url(), "dev-1", None);
        let q = c.quick_connect_start().unwrap();
        fake.expire();
        assert_eq!(c.quick_connect_check(&q.secret).unwrap_err(), Error::Gone);
        fake.set(|s| s.quick_connect = false);
        assert!(!c.quick_connect_enabled().unwrap());
        assert_eq!(c.quick_connect_start().unwrap_err(), Error::Denied);
        fake.set(|s| s.set_up = false);
        assert_eq!(find(&fake.address()).unwrap_err(), Error::NotSetUp);
        fake.set(|s| s.jellyfin = false);
        assert_eq!(find(&fake.address()).unwrap_err(), Error::NotJellyfin);
        // A port nobody listens on.
        let free = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        assert_eq!(find(&free.to_string()).unwrap_err(), Error::NoAnswer);
    }

    /// Against Jellyfin's public demo server, so not part of every run:
    /// `cargo test real_server -- --ignored`
    #[test]
    #[ignore = "needs the internet"]
    fn real_server() {
        let s = find("https://demo.jellyfin.org/stable/web/#/home").unwrap();
        let c = Client::new(&s.url, &uuid::Uuid::new_v4().to_string(), None);
        assert!(c.quick_connect_enabled().unwrap());
        let q = c.quick_connect_start().unwrap();
        assert_eq!(q.code.len(), 6);
        assert!(!c.quick_connect_check(&q.secret).unwrap());
        assert_eq!(c.quick_connect_check("nonsense").unwrap_err(), Error::Gone);
        assert_eq!(c.me().unwrap_err(), Error::Denied);
        println!("{} {} at {}", s.name, s.version, s.url);
    }

    #[test]
    fn knows_a_newer_version() {
        assert!(newer("0.2.0", "0.1.9") && newer("0.10.0", "0.9.0") && newer("1.0.0", "0.10.3"));
        assert!(!newer("0.1.0", "0.1.0") && !newer("0.1.0", "0.2.0") && !newer("what", "0.1.0"));
    }
}
