//! What people do, played in a test window against the fake server.

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use crate::connect::ASK_EVERY;
use crate::fake::Fake;
use crate::library::Choice;
use crate::session::Store;
use crate::shell::Shell;

pub(crate) struct App {
    shell: Entity<Shell>,
    pub(crate) cx: VisualTestContext,
}

fn open(store: &Store, cx: &mut TestAppContext) -> App {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let store = store.clone();
    let (shell, cx) = cx.add_window_view(|w, cx| Shell::new(store, None, w, cx));
    let mut app = App {
        shell,
        cx: cx.clone(),
    };
    app.settle();
    app
}

impl App {
    pub(crate) fn settle(&mut self) {
        self.cx.run_until_parked();
    }

    fn type_address(&mut self, s: &str) {
        self.cx.simulate_input(s);
        self.cx.simulate_keystrokes("enter");
        self.settle();
    }

    /// Lets the app ask the server about the code once.
    fn wait(&mut self) {
        self.cx.executor().advance_clock(ASK_EVERY);
        self.settle();
    }

    fn sees(&self) -> String {
        self.shell.read_with(&self.cx, |s, cx| s.describe(cx))
    }
}

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::at(dir.path().to_owned());
    (dir, store)
}

#[gpui::test]
fn signs_in_and_stays_signed_in(cx: &mut TestAppContext) {
    let (fake, (_dir, store)) = (Fake::start(), store());
    let mut app = open(&store, cx);
    assert_eq!(app.sees(), "address");
    app.type_address(&fake.address());
    assert_eq!(app.sees(), "code 482917 for attic");
    app.wait();
    assert_eq!(app.sees(), "code 482917 for attic");
    fake.approve();
    app.wait();
    assert_eq!(app.sees(), "home of test on attic, connected");

    let mut again = open(&store, cx);
    assert_eq!(again.sees(), "home of test on attic, connected");
    again
        .shell
        .update_in(&mut again.cx, |s, w, cx| s.sign_out(w, cx));
    again.settle();
    // Straight to the same server, now and at the next start.
    assert_eq!(again.sees(), "code 482918 for attic");
    assert_eq!(open(&store, cx).sees(), "code 482919 for attic");
}

#[gpui::test]
fn signs_in_with_name_and_password(cx: &mut TestAppContext) {
    let (fake, (_dir, store)) = (Fake::start(), store());
    fake.set(|s| s.quick_connect = false);
    let mut app = open(&store, cx);
    app.type_address(&fake.address());
    assert_eq!(app.sees(), "quick connect is off on attic");
    let page = app.shell.read_with(&app.cx, |s, _| s.connect());
    page.update_in(&mut app.cx, |p, w, cx| p.test_password(w, cx));
    app.settle();
    app.type_address("");
    app.type_address("wrong");
    assert!(app.sees().contains("Type your name"), "{}", app.sees());
    app.type_address("test");
    app.cx.simulate_keystrokes("secondary-a");
    app.type_address("wrong");
    assert!(app.sees().contains("password is wrong"), "{}", app.sees());
    app.type_address("open");
    assert_eq!(app.sees(), "home of test on attic, connected");
    assert_eq!(open(&store, cx).sees(), "home of test on attic, connected");
}

#[gpui::test]
fn wrong_addresses_are_explained(cx: &mut TestAppContext) {
    let (fake, (_dir, store)) = (Fake::start(), store());
    fake.set(|s| s.jellyfin = false);
    let mut app = open(&store, cx);
    app.type_address("");
    assert!(app.sees().contains("Type the address"), "{}", app.sees());
    app.type_address("my server");
    assert!(
        app.sees().contains("does not look like an address"),
        "{}",
        app.sees()
    );
    app.cx.simulate_keystrokes("secondary-a");
    app.type_address(&fake.address());
    assert!(app.sees().contains("it is not Jellyfin"), "{}", app.sees());
    // The message goes as soon as the address is changed.
    app.cx.simulate_input("1");
    assert_eq!(app.sees(), "address");
}

#[gpui::test]
fn a_code_that_ran_out_is_replaced(cx: &mut TestAppContext) {
    let (fake, (_dir, store)) = (Fake::start(), store());
    let mut app = open(&store, cx);
    app.type_address(&fake.address());
    fake.expire();
    app.wait();
    assert_eq!(app.sees(), "new code 482918 for attic");
    fake.set(|s| s.broken = true);
    app.wait();
    assert_eq!(app.sees(), "new code 482918 for attic, not answering");
    fake.set(|s| s.broken = false);
    app.wait();
    assert_eq!(app.sees(), "new code 482918 for attic");
}

#[gpui::test]
fn quick_connect_off_is_explained(cx: &mut TestAppContext) {
    let (fake, (_dir, store)) = (Fake::start(), store());
    fake.set(|s| s.quick_connect = false);
    let mut app = open(&store, cx);
    app.type_address(&fake.address());
    assert_eq!(app.sees(), "quick connect is off on attic");
}

#[gpui::test]
fn signed_out_by_the_server(cx: &mut TestAppContext) {
    let (fake, (_dir, store)) = (Fake::start(), store());
    let mut app = open(&store, cx);
    app.type_address(&fake.address());
    fake.approve();
    app.wait();
    // In trouble: stay signed in.
    fake.set(|s| s.broken = true);
    assert!(open(&store, cx).sees().ends_with("in trouble"));
    fake.set(|s| s.broken = false);
    // Taken back: straight to a new code, no address to type.
    fake.revoke();
    assert_eq!(open(&store, cx).sees(), "code 482918 for attic");
    assert_eq!(
        open(&store, cx).sees(),
        "code 482919 for attic",
        "the old sign-in is gone"
    );
}

#[gpui::test]
fn switches_between_servers(cx: &mut TestAppContext) {
    use crate::browse::Account;
    let (attic, barn, (_dir, store)) = (Fake::start(), Fake::start(), store());
    barn.set(|s| s.name = "barn");
    let mut app = open(&store, cx);
    let act = |app: &mut App, what: Account| {
        app.shell
            .update_in(&mut app.cx, |s, w, cx| s.account(&what, w, cx));
        app.settle();
    };
    app.type_address(&attic.address());
    attic.approve();
    app.wait();

    // Adding signs nobody out, and changing your mind is fine.
    act(&mut app, Account::Add);
    assert_eq!(app.sees(), "1 signed in, address");
    assert_eq!(open(&store, cx).sees(), "home of test on attic, connected");
    app.type_address(&barn.address());
    barn.approve();
    app.wait();
    assert_eq!(app.sees(), "home of test on barn, connected");
    let (mut a, mut b) = (String::new(), String::new());
    attic.set(|s| a = s.device.clone());
    barn.set(|s| b = s.device.clone());
    assert!(!a.is_empty() && !b.is_empty() && a != b, "{a} {b}");

    // There and back, without a code.
    let to = store.others()[0].clone();
    act(&mut app, Account::Switch(to));
    assert_eq!(app.sees(), "home of test on attic, connected");
    assert_eq!(open(&store, cx).sees(), "home of test on attic, connected");
    let barn_person = store.others()[0].clone();
    act(&mut app, Account::Switch(barn_person.clone()));
    assert_eq!(app.sees(), "home of test on barn, connected");

    // Signing out leaves the other one, one click away.
    act(&mut app, Account::SignOut);
    assert_eq!(app.sees(), "1 signed in, address");
    assert_eq!(open(&store, cx).sees(), "1 signed in, address");
    let left = store.others()[0].clone();
    act(&mut app, Account::Switch(left.clone()));
    assert_eq!(app.sees(), "home of test on attic, connected");
    // Lost sign-in: says so and asks again.
    act(&mut app, Account::Switch(barn_person));
    assert!(app.sees().ends_with("for barn"), "{}", app.sees());
}

impl App {
    /// Does one thing on a page and tells what is there afterwards.
    pub(crate) fn go(&mut self, to: &str) -> String {
        let b = self.shell.read_with(&self.cx, |s, _| s.browse());
        if !to.is_empty() {
            b.update_in(&mut self.cx, |b, w, cx| b.test_go(to, w, cx));
        }
        self.settle();
        self.cx
            .executor()
            .advance_clock(std::time::Duration::from_secs(1));
        self.settle();
        b.read_with(&self.cx, |b, cx| b.describe(cx))
    }
}

pub(crate) fn signed_in(cx: &mut TestAppContext) -> (Fake, tempfile::TempDir, App) {
    let (fake, (dir, store)) = (Fake::start(), store());
    let mut app = open(&store, cx);
    app.type_address(&fake.address());
    fake.approve();
    app.wait();
    (fake, dir, app)
}

#[gpui::test]
fn finds_the_place_in_a_long_show(cx: &mut TestAppContext) {
    let (_fake, _dir, mut app) = signed_in(cx);
    assert_eq!(app.go(""), "home rows 1 1 0 1 1");
    assert_eq!(app.go("films"), "films 2");
    assert_eq!(app.go("shows"), "shows 1");
    // Opens at the season of the next episode, not at number 1.
    let page = "The long one: 1112 episodes, season Some(2) with 57, next S2 E44";
    assert_eq!(
        app.go("first show"),
        format!("{page}, liked false, watched false")
    );
    assert!(app.go("20").contains("season Some(20) with 27"));
    assert!(app.go("0").contains("season Some(0) with 2,"));
    assert_eq!(app.go("back"), "shows 1");
    assert!(
        app.go("first show").contains("season Some(0)"),
        "keeps the season"
    );
}

#[gpui::test]
fn watchlist_reaches_home(cx: &mut TestAppContext) {
    let (_fake, _dir, mut app) = signed_in(cx);
    app.go("shows");
    app.go("first show");
    assert!(app.go("like").contains("liked true"));
    assert_eq!(app.go("home"), "home rows 1 1 1 1 1");
    app.go("shows");
    assert!(app.go("first show").contains("liked true"));
    assert!(app.go("like").contains("liked false"));
    assert_eq!(app.go("home"), "home rows 1 1 0 1 1");
}

#[gpui::test]
fn makes_a_first_watchlist_and_undoes_a_slip(cx: &mut TestAppContext) {
    let (fake, _dir, mut app) = signed_in(cx);
    // Film 1 is half watched, so it is no suggestion.
    let empty = "watchlist 0, 0 still on it, suggestions 1";
    assert_eq!(app.go("watchlist"), empty);
    let one = "watchlist 1, 1 still on it, suggestions 1";
    assert_eq!(app.go("add suggestion"), one);

    // Taken off by accident: it is still there to put back.
    let off = "watchlist 1, 0 still on it, suggestions 1";
    assert_eq!(app.go("first of watchlist"), off);
    assert_eq!(app.go("first of watchlist"), one);

    // The server remembers. With a list of your own there are no suggestions.
    app.go("films");
    let later = "watchlist 1, 1 still on it, suggestions 0";
    assert_eq!(app.go("watchlist"), later);
    app.go("first of watchlist");
    app.go("films");
    assert_eq!(app.go("watchlist"), empty);

    // The show is listed, film 2 is not: still no suggestions.
    app.go("shows");
    app.go("first show");
    app.go("like");
    assert_eq!(app.go("watchlist"), later);
    app.go("first of watchlist");
    app.go("films");
    assert_eq!(app.go("watchlist"), empty);

    // Not saved: it does not pretend.
    fake.set(|s| s.broken = true);
    assert_eq!(app.go("add suggestion"), empty);
}

#[gpui::test]
fn picks_a_language_for_a_whole_show(cx: &mut TestAppContext) {
    let (fake, _dir, mut app) = signed_in(cx);
    let b = app.shell.read_with(&app.cx, |s, _| s.browse());
    let l = b.read_with(&app.cx, |b, _| b.test_library());
    // The player kept these before.
    let before = Choice {
        audio: None,
        subtitles: Some("eng|Full".into()),
        delay: 5,
    };
    l.set_choice("long", &before).unwrap();
    app.go("shows");
    app.go("first show");
    app.go("languages");
    app.go("show in japanese");
    let after = Choice {
        audio: Some("jpn|".into()),
        ..before.clone()
    };
    assert_eq!(l.choice("long"), after, "the rest stays");
    app.go("show as in settings");
    assert_eq!(l.choice("long"), before);

    fake.set(|s| s.broken = true);
    app.go("show in japanese");
    fake.set(|s| s.broken = false);
    assert_eq!(l.choice("long"), before);
}

#[gpui::test]
fn opens_and_leaves_the_cast_of_a_show(cx: &mut TestAppContext) {
    let (_fake, _dir, mut app) = signed_in(cx);
    app.go("shows");
    let there = app.go("first show");
    app.go("cast");
    assert_eq!(app.go("first actor"), "Ann Actor: Film 2, Part 7");
    // Back to the cast, then to the episodes, then away.
    assert_eq!(app.go("back"), there);
    assert_eq!(app.go("escape"), there);
    assert_eq!(app.go("escape"), "shows 1");

    app.go("films");
    app.go("second film");
    app.go("film languages");
}

#[gpui::test]
fn looks_around_while_a_film_plays(cx: &mut TestAppContext) {
    let (_fake, _dir, mut app) = signed_in(cx);
    app.go("films");
    app.go("second film");
    let big = app.go("play");
    assert!(big.starts_with("player "), "{big}");
    for how in ["bar", "corner"] {
        let page = app.go(how);
        assert!(!page.starts_with("player"), "{page}");
        assert!(app.go("shows").starts_with("shows"));
        assert_eq!(app.go("grow"), big);
    }
    // From its own window into the bar.
    app.go("corner");
    assert_eq!(app.cx.windows().len(), 2);
    app.go("bar");
    assert_eq!(app.cx.windows().len(), 1);
    app.go("grow");

    // The button of the film that is on leads back to it.
    app.go("bar");
    app.go("films");
    app.go("second film");
    assert_eq!(app.go("play"), big);

    // Another film takes its place, also when it was in the small window.
    app.go("corner");
    app.go("shows");
    app.go("first show");
    let other = app.go("play");
    assert!(other.starts_with("player The long one"), "{other}");
    assert_eq!(app.cx.windows().len(), 1, "the small window is gone");

    // Closed from the bar, the page stays.
    let page = app.go("bar");
    assert_eq!(app.go("leave"), page);
}

#[gpui::test]
fn follows_an_actor_and_a_collection_and_comes_back(cx: &mut TestAppContext) {
    let (_fake, _dir, mut app) = signed_in(cx);
    app.go("films");
    assert!(app.go("second film").starts_with("Film 2: "));
    assert_eq!(app.go("first actor"), "Ann Actor: Film 2, Part 7");
    assert!(app.go("back").starts_with("Film 2: "));
    assert_eq!(app.go("back"), "films 2");

    assert_eq!(app.go("collections"), "collections 1");
    assert_eq!(app.go("first collection"), "The films: Film 1, Film 2");
    assert_eq!(app.go("back"), "collections 1");
}

#[gpui::test]
fn goes_to_an_episode_and_marks_a_season(cx: &mut TestAppContext) {
    let (_fake, _dir, mut app) = signed_in(cx);
    app.go("shows");
    app.go("first show");
    // 512 is counted through the seasons: the 57th of season 8 is 456.
    assert!(app.go("goto 512").contains("season Some(9) with 57"));
    assert!(app.go("goto s2 e4").contains("season Some(2) with 57"));
    assert!(app.go("goto 5000").contains("season Some(2)"), "stays");
    assert!(
        app.go("like season").contains("liked false"),
        "not the show"
    );
    assert_eq!(app.go("home"), "home rows 1 1 1 1 1");
}

#[gpui::test]
fn a_late_season_is_in_view_at_once(cx: &mut TestAppContext) {
    let (_fake, _dir, mut app) = signed_in(cx);
    assert!(app.go("season 15 card").contains("season Some(15)"));
    let b = app.shell.read_with(&app.cx, |s, _| s.browse());
    let (seen, without) = b.read_with(&app.cx, |b, _| b.test_strip());
    assert!(!without, "the row must be too long for this test");
    assert!(seen);
}

#[gpui::test]
fn filters_leave_a_way_back(cx: &mut TestAppContext) {
    let (_fake, _dir, mut app) = signed_in(cx);
    assert_eq!(app.go("films"), "films 2");
    assert_eq!(app.go("only drama"), "films 2, 0 shown");
    assert_eq!(app.go("everything"), "films 2");
}

#[gpui::test]
fn the_server_remembers_sound_and_subtitles(cx: &mut TestAppContext) {
    let (fake, _dir, app) = signed_in(cx);
    let b = app.shell.read_with(&app.cx, |s, _| s.browse());
    let l = b.read_with(&app.cx, |b, _| b.test_library());
    assert_eq!(l.choice("long"), Choice::default());
    let c = Choice {
        audio: Some("jpn|Stereo".into()),
        subtitles: Some("no".into()),
        delay: -12,
    };
    l.set_choice("long", &c).unwrap();
    assert_eq!(l.choice("long"), c);
    assert_eq!(l.choice("f1"), Choice::default());
    fake.set(|s| assert!(s.kept().contains("theirs"), "others' wishes stay"));
}

#[gpui::test]
fn a_mark_that_was_not_saved_is_taken_back(cx: &mut TestAppContext) {
    let (fake, _dir, mut app) = signed_in(cx);
    app.go("shows");
    app.go("first show");
    fake.set(|s| s.broken = true);
    assert!(app.go("like").contains("liked false"));
    // What was loaded stays readable without the server.
    assert_eq!(app.go("home"), "home rows 1 1 0 1 1");
}

#[gpui::test]
fn plays_in_order_and_comes_back(cx: &mut TestAppContext) {
    let (_fake, _dir, mut app) = signed_in(cx);
    app.go("shows");
    app.go("first show");
    let there = app.go("play");
    assert!(
        there.starts_with("player The long one S2 E44 from 0, next S2 E45"),
        "{there}"
    );
    assert!(app.go("leave").starts_with("The long one: 1112"));
    app.go("home");
    assert!(app.go("first resume").starts_with("Film 1: "));
    // A film that was started goes on where it stopped.
    assert!(app
        .go("play")
        .starts_with("player Film 1  from 600, next :"));
}

#[gpui::test]
fn searches_while_typing(cx: &mut TestAppContext) {
    let (_fake, _dir, mut app) = signed_in(cx);
    app.cx.simulate_keystrokes("secondary-k");
    app.cx.simulate_input("film");
    assert_eq!(app.go(""), "found 1");
}

#[gpui::test]
fn keys_work_after_the_focused_thing_is_gone(cx: &mut TestAppContext) {
    let (_fake, _dir, mut app) = signed_in(cx);
    app.go("shows");
    app.cx.simulate_keystrokes("tab tab tab tab tab tab tab");
    app.go("first show");
    app.go("play");
    app.cx.simulate_keystrokes("tab tab");
    app.go("leave");
    app.cx.simulate_keystrokes("escape");
    assert_eq!(app.go(""), "shows 1");
}

#[gpui::test]
fn a_smaller_copy_has_the_language_of_last_time(cx: &mut TestAppContext) {
    use crate::api::Error;
    let (fake, _dir, app) = signed_in(cx);
    let b = app.shell.read_with(&app.cx, |s, _| s.browse());
    let l = b.read_with(&app.cx, |b, _| b.test_library());
    let want = |audio: &str| Choice {
        audio: Some(audio.into()),
        ..Default::default()
    };
    let p = l
        .playable("f2", 0, &want("jpn|"), &Default::default())
        .unwrap();
    assert!(p.url.contains("static=true"), "{}", p.url);
    assert_eq!((p.smaller, p.subtitles.len()), (None, 0));

    let p = l
        .playable("f2", 2, &want("jpn|Commentary"), &Default::default())
        .unwrap();
    let s = p.smaller.unwrap();
    assert!(s.drawn, "the PGS ones are missing");
    assert!(p
        .url
        .ends_with("/videos/f2/master.m3u8?rate=4000000&sound=2"));
    assert_eq!(
        (s.session.as_str(), s.sound, s.sounds.len()),
        ("p1", Some(2), 2)
    );
    assert_eq!(p.subtitles.len(), 1, "those inside the file come beside it");
    let sub = &p.subtitles[0];
    assert_eq!((sub.key.as_str(), sub.first), ("eng|Full", true));
    // Never heard of this language: the one the file prefers.
    let p = l
        .playable("f2", 3, &want("hin|"), &Default::default())
        .unwrap();
    assert_eq!(p.smaller.unwrap().sound, Some(1));

    fake.set(|s| s.no_smaller = true);
    let e = l
        .playable("f2", 2, &Choice::default(), &Default::default())
        .err();
    assert_eq!(e, Some(Error::NoSmaller));
    assert!(l
        .playable("f2", 0, &Choice::default(), &Default::default())
        .is_ok());
}

#[gpui::test]
fn a_refresh_says_when_it_did_not_work(cx: &mut TestAppContext) {
    let (fake, _dir, mut app) = signed_in(cx);
    let b = app.shell.read_with(&app.cx, |s, _| s.browse());
    let fresh = |app: &App| b.read_with(&app.cx, |b, _| b.test_fresh());
    app.go("films");
    assert_eq!(app.go("refresh"), "films 2");
    assert_eq!(fresh(&app), (false, String::new()));

    fake.set(|s| s.broken = true);
    assert_eq!(app.go("refresh"), "films 2", "stays readable");
    let (busy, note) = fresh(&app);
    assert!(!busy && note.starts_with("Not refreshed."), "{note}");

    fake.set(|s| s.broken = false);
    app.go("refresh");
    assert_eq!(fresh(&app), (false, String::new()));

    // The search asks again too.
    app.cx.simulate_keystrokes("secondary-k");
    app.cx.simulate_input("film");
    assert_eq!(app.go(""), "found 1");
    assert_eq!(app.go("refresh"), "found 1");
    assert!(!fresh(&app).0);
}

#[gpui::test]
fn the_debug_console_opens_with_its_key_and_tells_no_secrets(cx: &mut TestAppContext) {
    let (fake, _dir, mut app) = signed_in(cx);
    let console = |app: &mut App| {
        app.cx.simulate_keystrokes("f12");
        app.settle();
        app.shell.read_with(&app.cx, |s, cx| s.console(cx))
    };
    let switch = |app: &mut App, on: bool| {
        app.cx
            .update(|_, cx| crate::settings::change(cx, |s| s.console = on))
    };
    assert_eq!(console(&mut app), "closed", "switched off in Settings");

    switch(&mut app, true);
    app.go("films");
    fake.set(|s| s.broken = true);
    app.go("refresh");
    let all = console(&mut app);
    assert!(all.contains("Jellyfin 12.4.0"), "{all}");
    assert!(
        all.contains("PROBLEM GET /Items  server error (503)"),
        "{all}"
    );
    for secret in ["127.0.0.1", "attic", "token", "u1", "Film", "userId"] {
        assert!(!all.contains(secret), "{secret} is in: {all}");
    }
    // Esc closes it and stays on the page.
    app.cx.simulate_keystrokes("escape");
    app.settle();
    let now = app.shell.read_with(&app.cx, |s, cx| s.console(cx));
    assert_eq!(now, "closed");
    assert_eq!(app.go(""), "films 2");

    // It works while somebody types, and off means off.
    app.cx.simulate_keystrokes("secondary-k");
    assert_ne!(console(&mut app), "closed");
    switch(&mut app, false);
    app.cx
        .executor()
        .advance_clock(std::time::Duration::from_millis(300));
    app.settle();
    let now = app.shell.read_with(&app.cx, |s, cx| s.console(cx));
    assert_eq!(now, "closed");
    assert!(crate::debug::lines().is_empty());

    // Switched on in the middle of a film, it still learns about the film.
    fake.set(|s| s.broken = false);
    app.go("shows");
    app.go("refresh");
    app.go("first show");
    app.go("play");
    let browse = app.shell.read_with(&app.cx, |s, _| s.browse());
    let player = browse.read_with(&app.cx, |b, _| b.test_player());
    player.update(&mut app.cx, |p, cx| p.refused(cx));
    app.go("");
    assert!(!player.read_with(&app.cx, |p, _| p.is_told()));
    for _ in 0..2 {
        switch(&mut app, true);
        app.go("");
        assert!(player.read_with(&app.cx, |p, _| p.is_told()));
        switch(&mut app, false);
        app.go("");
        assert!(!player.read_with(&app.cx, |p, _| p.is_told()));
    }
}
