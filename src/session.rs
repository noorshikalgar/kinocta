//! Remembers which server and user this computer is signed in to. The token
//! goes to the system's password store, everything else to a small file.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::api::{Client, Server, User};
use crate::settings::Settings;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub server: Server,
    pub user: User,
    /// The name of this computer for this sign-in. A server may end one
    /// sign-in when another starts under the same name. Empty: the first one,
    /// which uses the name in the file.
    #[serde(default)]
    pub device: String,
}

impl Session {
    pub fn same(&self, other: &Self) -> bool {
        self.user.id == other.user.id && self.server.id == other.server.id
    }
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    /// How servers tell this computer from others. Made once.
    #[serde(default)]
    device_id: String,
    session: Option<Session>,
    /// Signed in too, but not the one in use.
    #[serde(default)]
    others: Vec<Session>,
    /// Where to sign in again after signing out.
    #[serde(default)]
    last: Option<Server>,
}

impl File {
    fn put_in_use(&mut self, s: Session) {
        self.others.retain(|o| !o.same(&s));
        if let Some(old) = self.session.replace(s.clone()).filter(|o| !o.same(&s)) {
            self.others.insert(0, old);
        }
    }
}

#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
    service: String,
}

impl Store {
    /// `KINOCTA_DIR` moves everything elsewhere, to try things safely.
    pub fn open() -> Self {
        match std::env::var_os("KINOCTA_DIR") {
            Some(dir) => Self::at(dir.into()),
            None => {
                let store = Self::named("kinocta");
                store.take_over(&Self::named("jf-client"));
                store
            }
        }
    }

    fn named(name: &str) -> Self {
        Self {
            dir: directories::ProjectDirs::from("", "", name)
                .map(|d| d.config_dir().to_owned())
                .unwrap_or_else(|| format!("{name}-data").into()),
            service: name.into(),
        }
    }

    /// The app had another name before: bring the sign-in along, once. The
    /// old one goes away only when the new one is safely kept.
    fn take_over(&self, old: &Self) {
        if self.path().exists() || !old.path().exists() {
            return;
        }
        let f = old.read();
        if let Some(s) = &f.session {
            let Some(token) = old.token(s).ok().and_then(|e| e.get_password().ok()) else {
                return;
            };
            // Same device id, or the server sees a second computer.
            let kept = self.write(&f).is_ok() && self.save(s, &token);
            if !kept {
                let _ = std::fs::remove_file(self.path());
                return;
            }
        } else if self.write(&f).is_err() {
            return;
        }
        old.erase();
    }

    /// Leaves nothing of the sign-in on this computer.
    pub fn erase(&self) {
        self.forget();
        for s in self.others() {
            self.leave(&s);
        }
        let _ = std::fs::remove_file(self.settings_path());
        if std::fs::remove_file(self.path()).is_ok() {
            // Both only when empty: the folder, and the app's folder above it.
            let _ = std::fs::remove_dir(&self.dir);
            if let Some(up) = self.dir.parent().filter(|_| self.dir.ends_with("config")) {
                let _ = std::fs::remove_dir(up);
            }
        }
    }

    pub fn at(dir: PathBuf) -> Self {
        let service = format!("kinocta {}", dir.display());
        Self { dir, service }
    }

    fn path(&self) -> PathBuf {
        self.dir.join("session.json")
    }

    fn settings_path(&self) -> PathBuf {
        self.dir.join("settings.json")
    }

    pub fn settings(&self) -> Settings {
        std::fs::read(self.settings_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn keep_settings(&self, s: &Settings) -> std::io::Result<()> {
        self.swap(self.settings_path(), &serde_json::to_vec_pretty(s)?)
    }

    fn read(&self) -> File {
        std::fs::read(self.path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn write(&self, f: &File) -> std::io::Result<()> {
        self.swap(self.path(), &serde_json::to_vec_pretty(f)?)
    }

    fn swap(&self, path: PathBuf, all: &[u8]) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        // Write beside it, then swap: a crash never leaves half a file.
        let part = path.with_extension("part");
        std::fs::write(&part, all)?;
        std::fs::rename(part, path)
    }

    pub fn device_id(&self) -> String {
        let mut f = self.read();
        if f.device_id.is_empty() {
            f.device_id = uuid::Uuid::new_v4().to_string();
            let _ = self.write(&f);
        }
        f.device_id
    }

    fn token(&self, s: &Session) -> passwords::Result<passwords::Entry> {
        passwords::Entry::new(&self.service, &format!("{}@{}", s.user.id, s.server.id))
    }

    /// The saved session and its client, if both halves are there.
    pub fn load(&self) -> Option<(Session, Client)> {
        let session = self.read().session?;
        let client = self.client(&session)?;
        Some((session, client))
    }

    /// For somebody who is signed in on this computer.
    pub fn client(&self, s: &Session) -> Option<Client> {
        let token = self.token(s).ok()?.get_password().ok()?;
        let device = match s.device.is_empty() {
            true => self.device_id(),
            false => s.device.clone(),
        };
        Some(Client::new(&s.server.url, &device, Some(token)))
    }

    /// Everybody signed in here who is not the one in use.
    pub fn others(&self) -> Vec<Session> {
        self.read().others
    }

    /// The one in use first.
    pub fn people(&self) -> Vec<Session> {
        let f = self.read();
        f.session.into_iter().chain(f.others).collect()
    }

    /// The name of this computer for the next sign-in.
    pub fn next_device(&self) -> String {
        match self.people().is_empty() {
            true => String::new(),
            false => uuid::Uuid::new_v4().to_string(),
        }
    }

    /// Puts somebody who is already signed in in use.
    pub fn switch(&self, to: &Session) -> Option<(Session, Client)> {
        let client = self.client(to)?;
        let mut f = self.read();
        f.put_in_use(to.clone());
        // Not kept: it still works until the app closes.
        let _ = self.write(&f);
        Some((to.clone(), client))
    }

    /// Takes one of the others off this computer. The client can still tell
    /// the server.
    pub fn leave(&self, s: &Session) -> Option<Client> {
        let client = self.client(s);
        let mut f = self.read();
        f.others.retain(|o| !o.same(s));
        if let Ok(e) = self.token(s) {
            let _ = e.delete_credential();
        }
        let _ = self.write(&f);
        client
    }

    /// False when this computer could not keep it: the person is signed in,
    /// but only until the app closes.
    pub fn save(&self, session: &Session, token: &str) -> bool {
        let mut f = self.read();
        f.put_in_use(session.clone());
        self.token(session)
            .and_then(|e| e.set_password(token).and_then(|_| e.get_password()))
            // A full password store says yes and keeps nothing: look again.
            .is_ok_and(|kept| kept == token)
            && self.write(&f).is_ok()
    }

    /// The server of the last sign-in, when nobody is signed in now.
    pub fn last_server(&self) -> Option<Server> {
        let f = self.read();
        f.last.filter(|_| f.session.is_none())
    }

    pub fn forget(&self) {
        let mut f = self.read();
        if let Some(s) = f.session.take() {
            f.last = Some(s.server.clone());
            if let Ok(e) = self.token(&s) {
                let _ = e.delete_credential();
            }
            let _ = self.write(&f);
        }
    }
}

#[cfg(not(test))]
use keyring as passwords;

/// Tests never touch the real password store: it is small, and everything
/// left there stays on the developer's computer.
#[cfg(test)]
mod passwords {
    use std::collections::HashMap;
    use std::sync::Mutex;

    pub type Result<T> = std::result::Result<T, ()>;
    static ALL: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

    pub struct Entry(String);

    impl Entry {
        pub fn new(service: &str, user: &str) -> Result<Self> {
            Ok(Self(format!("{service} {user}")))
        }

        fn with<T>(&self, f: impl FnOnce(&mut HashMap<String, String>) -> T) -> T {
            f(ALL.lock().unwrap().get_or_insert_default())
        }

        pub fn set_password(&self, p: &str) -> Result<()> {
            self.with(|m| m.insert(self.0.clone(), p.into()));
            Ok(())
        }

        pub fn get_password(&self) -> Result<String> {
            self.with(|m| m.get(&self.0).cloned()).ok_or(())
        }

        pub fn delete_credential(&self) -> Result<()> {
            self.with(|m| m.remove(&self.0)).map(|_| ()).ok_or(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn someone() -> Session {
        Session {
            server: Server {
                url: "http://attic:8096".into(),
                name: "attic".into(),
                version: "12.4.0".into(),
                id: "s1".into(),
            },
            user: User {
                id: "u1".into(),
                name: "test".into(),
            },
            device: String::new(),
        }
    }

    #[test]
    fn several_people() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("p"));
        assert_eq!(store.next_device(), "", "the first uses the old name");
        let a = someone();
        assert!(store.save(&a, "secret-a"));
        let mut b = someone();
        b.user.id = "u2".into();
        b.device = store.next_device();
        assert!(!b.device.is_empty());
        assert!(store.save(&b, "secret-b"));
        assert_eq!(store.people(), [b.clone(), a.clone()]);

        // Signing in again does not make a second one.
        assert!(store.save(&b, "secret-c"));
        assert_eq!(store.people().len(), 2);
        assert_ne!(
            store.client(&a).unwrap().device_id,
            store.client(&b).unwrap().device_id
        );

        assert_eq!(store.switch(&a).unwrap().0, a);
        assert_eq!(store.load().unwrap().0, a);
        store.forget();
        assert!(store.load().is_none());
        assert_eq!(store.people(), [b.clone()], "the other one stays");
        assert!(store.switch(&a).is_none(), "gone is gone");
        assert!(store.leave(&b).is_some());
        assert!(store.people().is_empty() && store.client(&b).is_none());

        assert!(store.save(&a, "secret-a") && store.save(&b, "secret-b"));
        store.erase();
        assert!(store.client(&a).is_none() && store.client(&b).is_none());
        assert!(!dir.path().join("p").exists());
    }

    #[test]
    fn the_new_name_keeps_the_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let old = Store::at(dir.path().join("old"));
        let new = Store::at(dir.path().join("new"));
        new.take_over(&old);
        assert!(!new.path().exists(), "nothing to bring along");
        let id = old.device_id();
        assert!(old.save(&someone(), "secret"));

        new.take_over(&old);
        assert_eq!(new.load().unwrap().0, someone());
        assert_eq!(new.device_id(), id, "still the same computer");
        assert!(old.load().is_none() && !old.path().exists());

        // Never a second time: an old sign-in must not come back.
        assert!(old.save(&someone(), "secret"));
        new.forget();
        new.take_over(&old);
        assert!(new.load().is_none());

        // Half a sign-in stays where it is.
        let half = Store::at(dir.path().join("half"));
        assert!(half.save(&someone(), "secret"));
        half.token(&someone()).unwrap().delete_credential().unwrap();
        let third = Store::at(dir.path().join("third"));
        third.take_over(&half);
        assert!(!third.path().exists() && half.path().exists());
    }

    #[test]
    fn remembers_and_forgets() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("new"));
        assert!(store.load().is_none());
        let id = store.device_id();
        assert_eq!(store.device_id(), id);
        let session = someone();
        assert!(store.save(&session, "very-secret"));
        assert_eq!(store.load().unwrap().0, session);
        let file = std::fs::read_to_string(store.path()).unwrap();
        assert!(
            !file.contains("very-secret"),
            "the token must not be in the file"
        );
        store.forget();
        assert!(store.load().is_none());
        assert_eq!(store.device_id(), id, "still the same computer");
        std::fs::write(store.path(), "{broken").unwrap();
        assert!(store.load().is_none());
    }

    #[test]
    fn settings_survive_and_leave() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("k"));
        assert_eq!(store.settings(), Settings::default());
        let s = Settings {
            quality: 2,
            subtitle_size: 130,
            subtitles_low: false,
            ..Settings::default()
        };
        store.keep_settings(&s).unwrap();
        assert_eq!(store.settings(), s);

        // From another version, or changed by hand.
        let odd = br#"{"quality": 99, "subtitle_size": 900, "new_thing": true,
            "languages": {"audio": ["ja", "jpn", "no such", "eng"]}}"#;
        std::fs::write(store.settings_path(), odd).unwrap();
        let s = store.settings().sound();
        assert_eq!((s.quality, s.subtitle_size, s.play_next), (0, 200, true));
        assert!(s.subtitles_low, "new, so the file does not have it");
        assert_eq!(s.languages.audio, ["jpn", "eng"]);

        store.device_id();
        store.erase();
        assert!(!dir.path().join("k").exists());
    }
}
