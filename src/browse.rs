//! Everything after the sign-in: Home, films, shows, search, one film or
//! show, and the way into the player.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, Disableable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::api::{newer, newest_version, Client, Error, Result};
use crate::lang::{self, Languages, Show};
use crate::library::{self, Choice, Item, Kind, Library, Person, Shape, QUALITIES};
use crate::motion::{self, Motion, QUICK, TRAVEL};
use crate::pictures::Pictures;
use crate::player::{Closed, Moved, Player, BAR};
use crate::session::Session;
use crate::settings::{self, Escape, Settings};
use crate::theme::{self, size as ts};
use crate::{ui, APP_NAME, HOME, VERSION};

/// Passing the mouse over a card does nothing; resting on it does.
const DWELL: Duration = Duration::from_millis(280);
const TYPING: Duration = Duration::from_millis(250);
/// How long the refresh button says that all is new.
const FRESH: Duration = Duration::from_millis(1500);
const POSTER: (f32, f32) = (150., 225.);
const STILL: (f32, f32) = (256., 144.);
const EPISODE: f32 = 116.;

/// What somebody wants with the sign-ins of this computer.
pub enum Account {
    SignOut,
    Switch(Session),
    Add,
    Leave(Session),
}

enum Load<T> {
    Wait,
    Ready(T),
    Bad(Error),
}

type List = Load<Arc<Vec<Item>>>;

impl<T> Load<T> {
    fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(t) => Some(t),
            _ => None,
        }
    }

    /// A failed refresh does not take away what is already on screen.
    fn take(&mut self, r: Result<T>) {
        match (r, &self) {
            (Ok(t), _) => *self = Load::Ready(t),
            (Err(_), Load::Ready(_)) => {}
            (Err(e), _) => *self = Load::Bad(e),
        }
    }
}

/// Is there a newer version of the app?
#[derive(Clone, PartialEq)]
enum Update {
    Unknown,
    Busy,
    Newest,
    Ready(String),
    Failed,
}

/// What the refresh button shows.
#[derive(Clone, Copy, PartialEq)]
enum Refresh {
    Rest,
    Busy,
    Done,
}

#[derive(Clone, PartialEq)]
enum Page {
    Home,
    Films,
    Shows,
    Watchlist,
    Search,
    /// One film or show, by id.
    Item(String),
    Collections,
    /// Somebody, or a collection, by id.
    Shelf(String),
    Settings,
}

/// The rows of Home, in order. The watchlist has its own page.
#[derive(Clone, Copy, PartialEq)]
enum Row {
    Resume,
    Next,
    Watchlist,
    Films,
    Shows,
}

/// Its place in `ROWS`.
const WATCHLIST: usize = 2;

const ROWS: [(Row, &str, &str); 5] = [
    (Row::Resume, "Continue", "resume"),
    (Row::Next, "Next episodes", "next"),
    (Row::Watchlist, "Watchlist", "watchlist"),
    (Row::Films, "New films", "new-films"),
    (Row::Shows, "New episodes", "new-episodes"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Order {
    #[default]
    Name,
    Added,
    Rating,
    Year,
}

const ORDERS: [(Order, &str); 4] = [
    (Order::Name, "Name"),
    (Order::Added, "Newest here"),
    (Order::Rating, "Best rated"),
    (Order::Year, "Year"),
];

/// How a grid is sorted, and what it leaves out.
#[derive(Clone, Debug, Default, PartialEq)]
struct Sift {
    order: Order,
    genre: Option<String>,
    unwatched: bool,
}

impl Sift {
    fn apply(&self, l: &[Item]) -> Vec<Item> {
        let fits = |i: &&Item| {
            let genre = self.genre.as_ref();
            !(self.unwatched && i.user_data.played) && genre.is_none_or(|g| i.genres.contains(g))
        };
        let mut l: Vec<Item> = l.iter().filter(fits).cloned().collect();
        // Sorting keeps the name order among equals. Unknown goes last.
        match self.order {
            Order::Name => {}
            Order::Added => l.sort_by(|a, b| b.date_created.cmp(&a.date_created)),
            Order::Rating => l.sort_by(|a, b| {
                let r = |i: &Item| i.community_rating.unwrap_or(-1.);
                r(b).total_cmp(&r(a))
            }),
            Order::Year => l.sort_by_key(|i| std::cmp::Reverse(i.year)),
        }
        l
    }
}

const ESCAPES: [(Escape, &str, &str); 3] = [
    (
        Escape::Bar,
        "Small bar",
        "It goes on in a bar at the bottom of the window.",
    ),
    (
        Escape::Corner,
        "Small window",
        "It goes on in the corner, in front of everything. You can move it.",
    ),
    (Escape::Close, "Close", "It stops, and your place is kept."),
];

const SHOWS: [(Show, &str, &str); 4] = [
    (
        Show::File,
        "As the video says",
        "Each video decides by itself.",
    ),
    (
        Show::Always,
        "Always",
        "In the first of your languages that a video has.",
    ),
    (
        Show::Foreign,
        "For other languages",
        "Only when the audio is not in one of the languages below.",
    ),
    (
        Show::Never,
        "Never",
        "Until you turn them on for a show, or in the player.",
    ),
];

/// The films and shows of one person or collection.
struct Shelf {
    name: String,
    /// `None` for a person without a photo, and for a collection.
    photo: Option<String>,
    person: bool,
    about: Option<String>,
    items: List,
    scroll: ScrollHandle,
}

struct Detail {
    item: Item,
    episodes: List,
    next: Option<Item>,
    similar: Vec<Item>,
    /// The rows under a film.
    rows: [ScrollHandle; 2],
    season: Option<i64>,
    /// The seasons themselves, for the watchlist.
    seasons: Vec<Item>,
    /// The cast is shown in place of the episodes.
    cast: bool,
    /// Sound and subtitles for the whole show. `None`: not known yet.
    choice: Option<Choice>,
    /// What there is to choose from, sound and subtitles.
    languages: [Vec<String>; 2],
    /// The episode somebody asked to go to.
    goal: Option<String>,
    list: UniformListScrollHandle,
    /// The row of seasons.
    strip: ScrollHandle,
    /// The list still has to move to the episode to watch next.
    find_place: bool,
}

pub struct Browse {
    library: Library,
    session: Session,
    /// Signed in on this computer too.
    others: Vec<Session>,
    pictures: Entity<Pictures>,
    page: Page,
    back: Vec<Page>,
    rows: [List; 5],
    slides: [ScrollHandle; 5],
    /// How far Home, the search, the text of an item, the settings and the
    /// watchlist are scrolled.
    scrolls: [ScrollHandle; 5],
    /// For an empty watchlist. After the first pick they stay until the page is
    /// left: somebody may want more than one.
    suggestions: List,
    films: List,
    shows: List,
    /// Films, shows and collections.
    grids: [UniformListScrollHandle; 3],
    sifts: [Sift; 2],
    /// The sorted grids. Made again when the list or the wishes change.
    sifted: [Option<Arc<Vec<Item>>>; 2],
    details: HashMap<String, Detail>,
    collections: List,
    shelves: HashMap<String, Shelf>,
    query: Entity<InputState>,
    goto: Entity<InputState>,
    goto_error: Option<SharedString>,
    /// Goes up with every new page, so that each one arrives anew.
    turn: usize,
    goto_turn: usize,
    /// A row of cards on its way: which, from where, to where.
    glide: Option<(ScrollHandle, f32, f32, Motion)>,
    found: Option<List>,
    searching: Task<()>,
    chosen: Option<Item>,
    behind: (Option<String>, Option<String>),
    dwell: Task<()>,
    note: Option<SharedString>,
    refresh: Refresh,
    update: Update,
    /// Questions the server has not answered yet, and what went wrong with
    /// one of them.
    asking: usize,
    missed: Option<Error>,
    player: Option<(Entity<Player>, [Subscription; 3])>,
    focus: FocusHandle,
    _watch: Vec<Subscription>,
}

impl EventEmitter<Account> for Browse {}

impl Browse {
    pub fn new(
        session: Session,
        client: Client,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let pictures = cx.new(|cx| Pictures::new(client.clone(), cx));
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let goto = cx.new(|cx| InputState::new(window, cx).placeholder("Go to episode"));
        let watch = vec![
            cx.subscribe(&goto, |this, _, e: &InputEvent, cx| {
                if let InputEvent::Change | InputEvent::PressEnter { .. } = e {
                    this.go_to(cx);
                }
            }),
            cx.observe(&pictures, |_, _, cx| cx.notify()),
            // The thing with the focus went away, like the player's controls
            // in full screen. Without this no key would work any more.
            cx.on_focus_lost(window, |this, window, cx| match &this.player {
                Some((p, _)) if p.read(cx).full() => p.read(cx).focus_handle(cx).focus(window, cx),
                _ => this.focus.focus(window, cx),
            }),
            cx.subscribe(&query, |this, _, e: &InputEvent, cx| {
                if let InputEvent::Change = e {
                    this.search(cx);
                }
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self {
            library: Library {
                client,
                user: session.user.id.clone(),
            },
            session,
            others: vec![],
            pictures,
            page: Page::Home,
            back: vec![],
            rows: [Load::Wait, Load::Wait, Load::Wait, Load::Wait, Load::Wait],
            slides: Default::default(),
            scrolls: Default::default(),
            suggestions: Load::Wait,
            films: Load::Wait,
            shows: Load::Wait,
            grids: [
                UniformListScrollHandle::new(),
                UniformListScrollHandle::new(),
                UniformListScrollHandle::new(),
            ],
            sifts: Default::default(),
            sifted: Default::default(),
            details: HashMap::new(),
            collections: Load::Wait,
            shelves: HashMap::new(),
            query,
            goto,
            goto_error: None,
            turn: 0,
            goto_turn: 0,
            glide: None,
            found: None,
            searching: Task::ready(()),
            chosen: None,
            behind: (None, None),
            dwell: Task::ready(()),
            note: None,
            refresh: Refresh::Rest,
            update: Update::Unknown,
            asking: 0,
            missed: None,
            player: None,
            focus,
            _watch: watch,
        };
        this.arrive(cx);
        if settings::get(cx).check_updates {
            this.look_for_update(cx);
        }
        this
    }

    /// Asks the server away from the interface, then hands over the answer.
    fn ask<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        question: impl FnOnce(Library) -> Result<T> + Send + 'static,
        answer: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static,
    ) {
        let library = self.library.clone();
        self.asking += 1;
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { question(library) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.asking -= 1;
                this.missed = this.missed.or(r.as_ref().err().copied());
                answer(this, r, cx);
                this.refreshed(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Everything on this page, new from the server. What is there stays
    /// readable meanwhile.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refresh == Refresh::Busy || self.page == Page::Settings {
            return;
        }
        (self.refresh, self.missed) = (Refresh::Busy, None);
        self.pictures.update(cx, |p, _| p.retry());
        self.arrive(cx);
        if self.page == Page::Search {
            let words = self.query.read(cx).value().trim().to_owned();
            if !words.is_empty() {
                let asked = words.clone();
                self.ask(
                    cx,
                    move |l| l.search(&words),
                    move |this, r, cx| {
                        // Somebody may have typed on.
                        if this.query.read(cx).value().trim() == asked {
                            this.found.get_or_insert(Load::Wait).take(r.map(Arc::new));
                        }
                    },
                );
            }
        }
        if self.asking == 0 {
            self.refresh = Refresh::Rest;
        }
    }

    /// Was that the last answer of a refresh?
    fn refreshed(&mut self, cx: &mut Context<Self>) {
        if self.refresh != Refresh::Busy || self.asking > 0 {
            return;
        }
        if let Some(e) = self.missed.take() {
            self.refresh = Refresh::Rest;
            let why = crate::connect::explain(e, &self.session.server.name);
            self.note = Some(format!("Not refreshed. {why}").into());
            return;
        }
        self.refresh = Refresh::Done;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FRESH).await;
            let _ = this.update(cx, |this, cx| {
                if this.refresh == Refresh::Done {
                    this.refresh = Refresh::Rest;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn load_home(&mut self, cx: &mut Context<Self>) {
        for i in 0..ROWS.len() {
            self.load_row(i, cx);
        }
        cx.notify();
    }

    fn load_row(&mut self, i: usize, cx: &mut Context<Self>) {
        let row = ROWS[i].0;
        if let Load::Bad(_) = self.rows[i] {
            self.rows[i] = Load::Wait;
        }
        let question = move |l: Library| match row {
            Row::Resume => l.resume(),
            Row::Next => l.next_up(),
            Row::Watchlist => l.watchlist(),
            Row::Films => l.newest(Kind::Movie),
            Row::Shows => l.newest(Kind::Episode),
        };
        self.ask(cx, question, move |this, r, cx| {
            this.rows[i].take(r.map(Arc::new));
            if i == WATCHLIST && this.page == Page::Watchlist {
                this.suggest(cx);
            }
        });
    }

    fn suggest(&mut self, cx: &mut Context<Self>) {
        if !self.rows[WATCHLIST].ready().is_some_and(|l| l.is_empty()) {
            self.suggestions = Load::Ready(Arc::default());
            return;
        }
        self.ask(
            cx,
            |l| l.suggestions(),
            |this, r, _| this.suggestions.take(r.map(Arc::new)),
        );
    }

    fn load_all(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let list = if kind == Kind::Movie {
            &mut self.films
        } else {
            &mut self.shows
        };
        if let Load::Bad(_) = list {
            *list = Load::Wait;
        }
        self.ask(
            cx,
            move |l| l.all(kind),
            move |this, r, _| {
                let list = if kind == Kind::Movie {
                    &mut this.films
                } else {
                    &mut this.shows
                };
                list.take(r.map(Arc::new));
                this.sifted = Default::default();
            },
        );
    }

    fn load_collections(&mut self, cx: &mut Context<Self>) {
        if let Load::Bad(_) = self.collections {
            self.collections = Load::Wait;
        }
        self.ask(
            cx,
            |l| l.collections(),
            |this, r, _| this.collections.take(r.map(Arc::new)),
        );
    }

    fn load_shelf(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(s) = self.shelves.get_mut(id) else {
            return;
        };
        if let Load::Bad(_) = s.items {
            s.items = Load::Wait;
        }
        let person = s.person;
        let (a, b) = (id.to_owned(), id.to_owned());
        self.ask(
            cx,
            move |l| match person {
                true => l.with_person(&a),
                false => l.collection(&a),
            },
            move |this, r, _| {
                if let Some(s) = this.shelves.get_mut(&b) {
                    s.items.take(r.map(Arc::new));
                }
            },
        );
        let (a, b) = (id.to_owned(), id.to_owned());
        self.ask(
            cx,
            move |l| l.item(&a),
            move |this, r, _| {
                if let (Ok(i), Some(s)) = (r, this.shelves.get_mut(&b)) {
                    s.about = i.overview;
                }
            },
        );
    }

    fn open_shelf(&mut self, id: String, make: impl FnOnce() -> Shelf, cx: &mut Context<Self>) {
        self.shelves.entry(id.clone()).or_insert_with(make);
        self.open_page(Page::Shelf(id), cx);
    }

    fn open_person(&mut self, p: &Person, cx: &mut Context<Self>) {
        let make = || Shelf {
            name: p.name.clone(),
            photo: p.picture(),
            person: true,
            about: None,
            items: Load::Wait,
            scroll: ScrollHandle::new(),
        };
        self.open_shelf(p.id.clone(), make, cx);
    }

    fn load_item(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(d) = self.details.get_mut(id) else {
            return;
        };
        if let Load::Bad(_) = d.episodes {
            d.episodes = Load::Wait;
        }
        let show = d.item.kind == Kind::Series;
        let (a, b) = (id.to_owned(), id.to_owned());
        self.ask(
            cx,
            move |l| l.item(&a),
            move |this, r, _| {
                if let (Ok(i), Some(d)) = (r, this.details.get_mut(&b)) {
                    if !show {
                        d.languages = library::languages_of([&i]);
                    }
                    d.item = i;
                }
            },
        );
        let (a, b) = (id.to_owned(), id.to_owned());
        self.ask(
            cx,
            move |l| l.read_choice(&a),
            move |this, r, _| {
                if let (Ok(c), Some(d)) = (r, this.details.get_mut(&b)) {
                    d.choice = Some(c);
                }
            },
        );
        if !show {
            let (a, b) = (id.to_owned(), id.to_owned());
            self.ask(
                cx,
                move |l| l.similar(&a),
                move |this, r, _| {
                    if let (Ok(l), Some(d)) = (r, this.details.get_mut(&b)) {
                        d.similar = l;
                    }
                },
            );
            return;
        }
        let (a, b) = (id.to_owned(), id.to_owned());
        self.ask(
            cx,
            move |l| l.languages(&a),
            move |this, r, _| {
                if let (Ok(l), Some(d)) = (r, this.details.get_mut(&b)) {
                    d.languages = l;
                }
            },
        );
        let (a, b) = (id.to_owned(), id.to_owned());
        self.ask(
            cx,
            move |l| l.seasons(&a),
            move |this, r, _| {
                if let (Ok(l), Some(d)) = (r, this.details.get_mut(&b)) {
                    d.seasons = l;
                }
            },
        );
        let (a, b) = (id.to_owned(), id.to_owned());
        self.ask(
            cx,
            move |l| l.next_of(&a),
            move |this, r, _| {
                if let (Ok(n), Some(d)) = (r, this.details.get_mut(&b)) {
                    d.next = n;
                    d.settle();
                }
            },
        );
        let (a, b) = (id.to_owned(), id.to_owned());
        self.ask(
            cx,
            move |l| l.episodes(&a),
            move |this, r, cx| {
                if let Some(d) = this.details.get_mut(&b) {
                    d.episodes.take(r.map(Arc::new));
                    d.settle();
                    // The row of seasons can only scroll once it has been
                    // drawn, so draw a second time.
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(32))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if let Some(d) = this.details.get(&b) {
                                d.show_chip();
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
            },
        );
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let words = self.query.read(cx).value().trim().to_owned();
        if words.is_empty() {
            self.found = None;
            self.searching = Task::ready(());
            return cx.notify();
        }
        if self.page != Page::Search {
            self.open_page(Page::Search, cx);
        }
        if self.found.is_none() {
            self.found = Some(Load::Wait);
        }
        let library = self.library.clone();
        self.searching = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING).await;
            let r = cx
                .background_executor()
                .spawn(async move { library.search(&words) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.found = Some(match r {
                    Ok(l) => Load::Ready(Arc::new(l)),
                    Err(e) => Load::Bad(e),
                });
                cx.notify();
            });
        });
        cx.notify();
    }

    fn open_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == page {
            return;
        }
        match &page {
            Page::Item(_) | Page::Search | Page::Settings | Page::Shelf(_) => {
                self.back.push(self.page.clone())
            }
            _ => self.back.clear(),
        }
        self.page = page;
        self.turn += 1;
        self.dwell = Task::ready(());
        self.arrive(cx);
    }

    /// What is in memory shows at once; the server is asked for changes.
    fn arrive(&mut self, cx: &mut Context<Self>) {
        self.note = None;
        match self.page.clone() {
            Page::Home => {
                self.load_home(cx);
                // Its tab is there when the server has any.
                self.load_collections(cx)
            }
            Page::Films => self.load_all(Kind::Movie, cx),
            Page::Collections => self.load_collections(cx),
            Page::Shelf(id) => self.load_shelf(&id, cx),
            Page::Shows => self.load_all(Kind::Series, cx),
            Page::Watchlist => {
                // Those of an earlier visit would flash by.
                if self.rows[WATCHLIST].ready().is_some_and(|l| !l.is_empty()) {
                    self.suggestions = Load::Ready(Arc::default());
                }
                self.load_row(WATCHLIST, cx)
            }
            Page::Item(id) => self.load_item(&id, cx),
            Page::Search | Page::Settings => {}
        }
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.back.pop() {
            self.page = p;
            self.turn += 1;
            self.arrive(cx);
        }
    }

    /// A film or show opens its page, a season its show, an episode plays.
    pub fn open(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        if item.kind == Kind::Episode {
            return self.play(item, None, window, cx);
        }
        if item.kind == Kind::BoxSet {
            let make = || Shelf {
                name: item.name.clone(),
                photo: None,
                person: false,
                about: item.overview.clone(),
                items: Load::Wait,
                scroll: ScrollHandle::new(),
            };
            return self.open_shelf(item.id.clone(), make, cx);
        }
        self.open_details(item, cx);
    }

    fn open_details(&mut self, item: Item, cx: &mut Context<Self>) {
        let season = match item.kind {
            Kind::Season => item.number,
            Kind::Episode => item.season,
            _ => None,
        };
        let stub = match item.kind {
            Kind::Season | Kind::Episode => item.show().unwrap_or(item),
            _ => item,
        };
        let id = stub.id.clone();
        let d = self.details.entry(id.clone()).or_insert_with(|| Detail {
            item: stub,
            episodes: Load::Wait,
            next: None,
            similar: vec![],
            rows: Default::default(),
            season: None,
            seasons: vec![],
            cast: false,
            choice: None,
            languages: Default::default(),
            goal: None,
            list: UniformListScrollHandle::new(),
            strip: ScrollHandle::new(),
            find_place: true,
        });
        if season.is_some() {
            d.season = season;
        }
        self.open_page(Page::Item(id), cx);
    }

    /// Ends the film that is on. What was seen is still written down.
    pub fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((p, watch)) = self.player.take() {
            p.update(cx, |p, cx| p.close(window, cx));
            watch.into_iter().for_each(Subscription::detach);
        }
    }

    /// `start`: seconds, or `None` to go on where the person stopped.
    fn play(
        &mut self,
        item: Item,
        start: Option<f64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = |p: &Entity<Player>| start.is_none() && p.read(cx).plays(&item.id);
        if let Some((p, _)) = self.player.as_ref().filter(|p| same(&p.0)) {
            // It is on already, in the small player.
            return p.clone().update(cx, |p, cx| p.grow(cx));
        }
        self.stop(window, cx);
        let start = start.unwrap_or(item.position());
        let show = item
            .series_id
            .clone()
            .filter(|_| item.kind == Kind::Episode);
        let known = show
            .as_ref()
            .and_then(|s| self.details.get(s)?.episodes.ready().cloned());
        let at = known
            .as_ref()
            .and_then(|l| l.iter().position(|e| e.id == item.id));
        let (queue, at) = match (known, at) {
            (Some(l), Some(at)) => (l, at),
            _ => {
                // Start at once, the other episodes follow.
                if let Some(show) = show {
                    self.ask(
                        cx,
                        move |l| l.episodes(&show),
                        |this, r, cx| {
                            if let (Ok(l), Some((p, _))) = (r, &this.player) {
                                p.update(cx, |p, cx| p.set_queue(Arc::new(l), cx));
                            }
                        },
                    );
                }
                (Arc::new(vec![item]), 0)
            }
        };
        let (library, pictures) = (self.library.clone(), self.pictures.clone());
        let player = cx.new(|cx| Player::new(library, pictures, queue, at, start, window, cx));
        let closed = cx.subscribe_in(&player, window, |this, p, e: &Closed, window, cx| {
            // Another film may have taken its place already.
            if this.player.as_ref().is_some_and(|now| now.0 == *p) {
                this.player = None;
            }
            // Behind a small player the page is there already.
            this.turn += usize::from(e.1);
            for (id, at, done) in &e.0 {
                this.patch(id, |i| {
                    i.set_position(*at);
                    i.user_data.played |= *done;
                });
            }
            if !this.immersive(cx) {
                this.focus.focus(window, cx);
            }
            // The server needs a moment to write down where we stopped.
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.load_home(cx);
                    if let Page::Item(id) = this.page.clone() {
                        this.load_item(&id, cx);
                    }
                });
            })
            .detach();
            cx.notify();
        });
        let moved = cx.subscribe_in(&player, window, |this, p, _: &Moved, window, cx| {
            if this.player.as_ref().is_none_or(|now| now.0 != *p) {
                return;
            }
            match p.read(cx).full() {
                true => p.read(cx).focus_handle(cx).focus(window, cx),
                false => this.focus.focus(window, cx),
            }
            cx.notify();
        });
        let drawn = cx.observe(&player, |_, _, cx| cx.notify());
        self.player = Some((player, [closed, moved, drawn]));
        cx.notify();
    }

    /// Changes one item everywhere it is shown.
    fn patch(&mut self, id: &str, f: impl Fn(&mut Item)) {
        self.sifted = Default::default();
        let lists =
            self.rows
                .iter_mut()
                .chain([&mut self.films, &mut self.shows, &mut self.suggestions]);
        let lists = lists.chain(self.found.as_mut());
        let lists = lists.chain(self.shelves.values_mut().map(|s| &mut s.items));
        for l in lists.chain(self.details.values_mut().map(|d| &mut d.episodes)) {
            if let Load::Ready(l) = l {
                if l.iter().any(|i| i.id == id) {
                    Arc::make_mut(l)
                        .iter_mut()
                        .filter(|i| i.id == id)
                        .for_each(&f);
                }
            }
        }
        for d in self.details.values_mut() {
            if d.item.id == id {
                f(&mut d.item);
            }
            let all = d.seasons.iter_mut().chain(&mut d.similar);
            all.filter(|s| s.id == id).for_each(&f);
            if let Some(n) = d.next.as_mut().filter(|n| n.id == id) {
                f(n);
            }
        }
    }

    fn mark(&mut self, item: &Item, cx: &mut Context<Self>) {
        let (on, was) = (!item.user_data.played, item.position());
        let (id, show) = (item.id.clone(), item.series_id.clone());
        let change = move |i: &mut Item, on: bool, at: f64| {
            i.user_data.played = on;
            i.set_position(at);
        };
        self.patch(&id, |i| change(i, on, 0.));
        let whole_show = item.kind == Kind::Series;
        let whole_season = item.kind == Kind::Season;
        let q = id.clone();
        self.ask(
            cx,
            move |l| l.set_played(&q, on),
            move |this, r, cx| match r {
                Ok(()) if whole_show => this.load_item(&id, cx),
                Ok(()) if whole_season => {
                    if let Some(s) = show {
                        this.load_item(&s, cx);
                    }
                }
                Ok(()) => {
                    if let Some(s) = show {
                        this.load_next(s, cx);
                    }
                }
                Err(e) => {
                    this.patch(&id, |i| change(i, !on, was));
                    this.complain(e);
                }
            },
        );
        cx.notify();
    }

    fn load_next(&mut self, show: String, cx: &mut Context<Self>) {
        let id = show.clone();
        self.ask(
            cx,
            move |l| l.next_of(&show),
            move |this, r, _| {
                if let (Ok(n), Some(d)) = (r, this.details.get_mut(&id)) {
                    d.next = n;
                }
            },
        );
    }

    fn like(&mut self, item: &Item, cx: &mut Context<Self>) {
        let (id, on) = (item.id.clone(), !item.liked());
        self.patch(&id, |i| i.user_data.likes = on.then_some(true));
        // On its own page nothing moves away under the mouse: what is taken
        // off stays until the page is left, what is new comes at the end.
        let mut added = false;
        if let (Page::Watchlist, Load::Ready(l)) = (&self.page, &mut self.rows[WATCHLIST]) {
            if on && l.iter().all(|i| i.id != id) {
                let mut new = item.clone();
                new.user_data.likes = Some(true);
                Arc::make_mut(l).push(new);
                added = true;
            }
        }
        let q = id.clone();
        self.ask(
            cx,
            move |l| l.set_liked(&q, on),
            move |this, r, cx| match r {
                Ok(()) if this.page == Page::Watchlist => {}
                Ok(()) => this.load_row(WATCHLIST, cx),
                Err(e) => {
                    if let (true, Load::Ready(l)) = (added, &mut this.rows[WATCHLIST]) {
                        Arc::make_mut(l).retain(|i| i.id != id);
                    }
                    this.patch(&id, |i| i.user_data.likes = (!on).then_some(true));
                    this.complain(e);
                }
            },
        );
        cx.notify();
    }

    fn complain(&mut self, e: Error) {
        let why = crate::connect::explain(e, &self.session.server.name);
        self.note = Some(format!("Not saved. {why}").into());
    }

    /// The player wants the whole window, title bar and all.
    pub fn immersive(&self, cx: &App) -> bool {
        self.player.as_ref().is_some_and(|p| p.0.read(cx).full())
    }

    /// Is there a bar with the film under the page? Also when the film is in
    /// its own window: somebody who comes back finds it here.
    pub fn with_bar(&self, cx: &App) -> bool {
        self.player.as_ref().is_some_and(|p| !p.0.read(cx).full())
    }

    /// The height there is for a page.
    fn tall(&self, window: &Window, cx: &App) -> f32 {
        let bar = if self.with_bar(cx) { BAR } else { 0. };
        f32::from(window.viewport_size().height) - bar
    }

    /// Is a refresh still going on, and what does the page complain about?
    #[cfg(test)]
    pub fn test_fresh(&self) -> (bool, String) {
        let note = self.note.clone().unwrap_or_default();
        (self.refresh == Refresh::Busy, note.to_string())
    }

    /// The page in words, for the journey tests.
    #[cfg(test)]
    pub fn describe(&self, cx: &App) -> String {
        let on = self.player.as_ref().filter(|p| p.0.read(cx).full());
        if let Some((p, _)) = on {
            return p.read(cx).describe();
        }
        let count = |l: &List| match l {
            Load::Wait => "waiting".to_owned(),
            Load::Ready(l) => l.len().to_string(),
            Load::Bad(e) => format!("{e:?}"),
        };
        match &self.page {
            Page::Home => format!(
                "home rows {}",
                self.rows.iter().map(count).collect::<Vec<_>>().join(" ")
            ),
            Page::Films => {
                let all = count(&self.films);
                let shown = self.films.ready().map(|l| self.sifts[0].apply(l).len());
                match shown.map(|n| n.to_string()) {
                    Some(n) if n != all => format!("films {all}, {n} shown"),
                    _ => format!("films {all}"),
                }
            }
            Page::Shows => format!("shows {}", count(&self.shows)),
            Page::Watchlist => {
                let all = self.rows[WATCHLIST].ready().map_or(&[][..], |l| l);
                format!(
                    "watchlist {}, {} still on it, suggestions {}",
                    count(&self.rows[WATCHLIST]),
                    all.iter().filter(|i| i.liked()).count(),
                    count(&self.suggestions)
                )
            }
            Page::Search => format!(
                "found {}",
                self.found.as_ref().map_or("nothing yet".into(), count)
            ),
            Page::Settings => "settings".into(),
            Page::Collections => format!("collections {}", count(&self.collections)),
            Page::Shelf(id) => {
                let s = &self.shelves[id];
                let names = s.items.ready().map_or(vec![], |l| {
                    l.iter().map(|i| i.name.as_str()).collect::<Vec<_>>()
                });
                format!("{}: {}", s.name, names.join(", "))
            }
            Page::Item(id) => {
                let d = &self.details[id];
                format!(
                    "{}: {} episodes, season {:?} with {}, next {}, liked {}, watched {}",
                    d.item.name,
                    count(&d.episodes),
                    d.season,
                    d.shown().len(),
                    d.to_play().map(|n| n.code()).unwrap_or_default(),
                    d.item.liked(),
                    d.item.user_data.played,
                )
            }
        }
    }

    #[cfg(test)]
    pub fn test_player(&self) -> Entity<Player> {
        self.player.as_ref().expect("a player").0.clone()
    }

    #[cfg(test)]
    pub fn test_library(&self) -> Library {
        self.library.clone()
    }

    /// Is the chosen season fully in view in its row? And was it there
    /// before any scrolling?
    #[cfg(test)]
    pub fn test_strip(&self) -> (bool, bool) {
        let Page::Item(id) = &self.page else { panic!() };
        let d = &self.details[id];
        let chip = d.strip.bounds_for_item(d.chip()).expect("drawn");
        let (row, by) = (d.strip.bounds(), d.strip.offset().x);
        let seen = |by: Pixels| chip.left() + by >= row.left() && chip.right() + by <= row.right();
        (seen(by), seen(px(0.)))
    }

    #[cfg(test)]
    pub fn test_go(&mut self, to: &str, window: &mut Window, cx: &mut Context<Self>) {
        match to {
            "home" => self.open_page(Page::Home, cx),
            "films" => self.open_page(Page::Films, cx),
            "shows" => self.open_page(Page::Shows, cx),
            "watchlist" => self.open_page(Page::Watchlist, cx),
            "add suggestion" => {
                let i = self.suggestions.ready().unwrap()[0].clone();
                self.like(&i, cx)
            }
            "first of watchlist" => {
                let i = self.rows[WATCHLIST].ready().unwrap()[0].clone();
                self.like(&i, cx)
            }
            "back" => self.go_back(cx),
            "cast" => {
                let Page::Item(id) = &self.page else { panic!() };
                self.details.get_mut(id).unwrap().cast = true;
            }
            "escape" => {
                if !self.shut_cast(cx) {
                    self.go_back(cx)
                }
            }
            "film languages" => {
                let Page::Item(id) = &self.page else { panic!() };
                let d = &self.details[id];
                assert!(d.choice.is_some(), "loaded");
                assert_eq!(d.languages, [vec!["eng", "jpn"], vec!["eng"]]);
            }
            "languages" | "show in japanese" | "show as in settings" => {
                let Page::Item(id) = self.page.clone() else {
                    panic!()
                };
                assert!(self.details[&id].choice.is_some(), "loaded");
                assert_eq!(
                    self.details[&id].languages,
                    [vec!["eng", "jpn"], vec!["eng"]]
                );
                match to {
                    "show in japanese" => self.choose(&id, true, Some("jpn|".into()), cx),
                    "show as in settings" => self.choose(&id, true, None, cx),
                    _ => {}
                }
            }
            "collections" => {
                let any = self.collections.ready().is_some_and(|l| !l.is_empty());
                assert!(any, "Home knows them, so the tab is there");
                self.open_page(Page::Collections, cx)
            }
            "first collection" => {
                let i = self.collections.ready().unwrap()[0].clone();
                self.open(i, window, cx)
            }
            "second film" => {
                let i = self.films.ready().unwrap()[1].clone();
                self.open(i, window, cx)
            }
            "first actor" => {
                let Page::Item(id) = &self.page else { panic!() };
                let p = self.details[id].item.people[0].clone();
                self.open_person(&p, cx)
            }
            "only drama" => {
                let s = Sift {
                    genre: Some("Drama".into()),
                    ..Default::default()
                };
                self.sift(0, s, cx)
            }
            "everything" => self.sift(0, Sift::default(), cx),
            "like season" => {
                let Page::Item(id) = &self.page else { panic!() };
                let d = &self.details[id];
                let s = d.this_season().unwrap();
                self.like(&s, cx)
            }
            goto if goto.starts_with("goto ") => {
                let words = goto[5..].to_owned();
                self.goto.update(cx, |g, cx| g.set_value(words, window, cx));
                self.go_to(cx)
            }
            "season 15 card" => {
                let all = self.library.seasons("long").unwrap();
                let i = all.into_iter().find(|s| s.id == "s15").unwrap();
                self.open(i, window, cx)
            }
            "refresh" => {
                self.refresh(cx);
                assert!(self.refresh == Refresh::Busy);
            }
            "first show" => {
                let i = self.shows.ready().unwrap()[0].clone();
                self.open(i, window, cx)
            }
            "first resume" => {
                let i = self.rows[0].ready().unwrap()[0].clone();
                self.open(i, window, cx)
            }
            "bar" | "corner" => {
                let p = self.player.as_ref().unwrap().0.clone();
                let how = if to == "bar" {
                    Escape::Bar
                } else {
                    Escape::Corner
                };
                p.update(cx, |p, cx| p.shrink(how, window, cx))
            }
            "grow" => {
                let p = self.player.as_ref().unwrap().0.clone();
                p.update(cx, |p, cx| p.grow(cx))
            }
            "leave" => {
                let p = self.player.as_ref().unwrap().0.clone();
                p.update(cx, |p, cx| p.close(window, cx))
            }
            _ => {
                let Page::Item(id) = &self.page else {
                    panic!("no item page")
                };
                let d = self.details.get_mut(id).unwrap();
                match to {
                    "like" => {
                        let i = d.item.clone();
                        self.like(&i, cx)
                    }
                    "play" => {
                        let i = d.to_play().unwrap();
                        self.play(i, None, window, cx)
                    }
                    n => d.season = n.parse().ok(),
                }
            }
        }
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = &e.keystroke.modifiers;
        match e.keystroke.key.as_str() {
            "k" | "f" if m.secondary(cx) => {
                self.query.update(cx, |q, cx| q.focus(window, cx));
            }
            "left" if m.alt => self.go_back(cx),
            // The way back and the refresh of every Mac program.
            "[" if m.platform => self.go_back(cx),
            "r" if m.platform => self.refresh(cx),
            "escape" => {
                if !crate::console::shut(cx) && !self.shut_cast(cx) {
                    self.focus.focus(window, cx);
                    self.go_back(cx);
                }
            }
            "f5" => self.refresh(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub fn set_others(&mut self, others: Vec<Session>, cx: &mut Context<Self>) {
        self.others = others;
        cx.notify();
    }

    /// Who is watching, from which server, and everybody else signed in here.
    fn people(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let words = |s: &Session| format!("{}, {}", s.user.name, s.server.name);
        let now = words(&self.session);
        let others: Vec<_> = self.others.iter().map(|s| (words(s), s.clone())).collect();
        let this = cx.entity().downgrade();
        ui::round("people", "circle-user-round", &now, cx).dropdown_menu(move |mut m, _, _| {
            m = m.min_w(px(220.));
            if others.len() > 8 {
                m = m.max_h(px(420.)).scrollable(true);
            }
            m = m.item(PopupMenuItem::new(now.clone()).checked(true));
            for (words, s) in &others {
                let (this, s) = (this.clone(), s.clone());
                m = m.item(PopupMenuItem::new(words.clone()).on_click(move |_, _, cx| {
                    let _ = this.update(cx, |_, cx| cx.emit(Account::Switch(s.clone())));
                }));
            }
            let this = this.clone();
            m.separator()
                .item(
                    PopupMenuItem::new("Add a server or person").on_click(move |_, _, cx| {
                        let _ = this.update(cx, |_, cx| cx.emit(Account::Add));
                    }),
                )
        })
    }

    fn rest_on(&mut self, item: &Item, on: bool, cx: &mut Context<Self>) {
        if !on || self.page != Page::Home {
            self.dwell = Task::ready(());
            return;
        }
        let item = item.clone();
        self.dwell = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DWELL).await;
            let _ = this.update(cx, |this, cx| {
                this.chosen = Some(item);
                cx.notify();
            });
        });
    }

    fn head(&self, cx: &mut Context<Self>) -> Div {
        let tab = |id: &'static str, words: &'static str, page: Page, cx: &mut Context<Self>| {
            ui::chip(id, words, self.page == page, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.open_page(page.clone(), cx)))
        };
        h_flex()
            .h(px(56.))
            .px_4()
            .gap_1()
            .flex_shrink_0()
            .when(!self.back.is_empty(), |d| {
                d.child(
                    ui::round("back", "arrow-left", "Back (Esc)", cx)
                        .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                )
            })
            .child(tab("home", "Home", Page::Home, cx))
            .child(tab("films", "Films", Page::Films, cx))
            .child(tab("shows", "Shows", Page::Shows, cx))
            .child(tab("watchlist-tab", "Watchlist", Page::Watchlist, cx))
            .when(
                self.collections.ready().is_some_and(|l| !l.is_empty()),
                |d| d.child(tab("collections-tab", "Collections", Page::Collections, cx)),
            )
            .child(div().flex_1())
            // Narrower in a small window, where the tabs need the room.
            .child(
                div().w(px(220.)).min_w(px(120.)).flex_shrink_1().child(
                    Styled::h(Input::new(&self.query), px(36.))
                        .cleanable(true)
                        .prefix(ui::icon("search").size(px(16.))),
                ),
            )
            .child({
                let (icon, tip) = match self.refresh {
                    Refresh::Done => ("check", "Up to date"),
                    _ => ("refresh-cw", "Refresh (F5)"),
                };
                ui::round("refresh", icon, tip, cx)
                    .loading_icon(ui::icon("refresh-cw").size(px(20.)))
                    .loading(self.refresh == Refresh::Busy)
                    .disabled(self.page == Page::Settings)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)))
            })
            .child(self.people(cx))
            .child({
                let (icon, tip) = match &self.update {
                    Update::Ready(v) => {
                        ("circle-arrow-up", format!("Settings. Version {v} is ready"))
                    }
                    _ => ("settings", "Settings".into()),
                };
                ui::round("settings", icon, &tip, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.open_page(Page::Settings, cx)))
            })
    }

    /// The artwork behind Home and the item page, with room to read on it.
    fn backdrop(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let item = match &self.page {
            Page::Home => self.chosen(),
            Page::Item(id) => self.details.get(id).map(|d| d.item.clone()),
            _ => None,
        }?;
        let path = item.picture(Shape::Backdrop);
        if path != self.behind.0 {
            self.behind = (path, self.behind.0.take());
        }
        let mut get = |p: &Option<String>| {
            p.as_ref()
                .and_then(|p| self.pictures.update(cx, |l, _| l.get(p)))
                .map(|p| p.0)
        };
        let (new, old) = (get(&self.behind.0), get(&self.behind.1));
        let full = |p: Arc<RenderImage>| {
            img(p)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
        };
        let shade = |angle: f32, from: u32, to: u32| {
            div().absolute().size_full().bg(linear_gradient(
                angle,
                linear_color_stop(rgba(from), 0.),
                linear_color_stop(rgba(to), 1.),
            ))
        };
        let name: SharedString = self.behind.0.clone().unwrap_or_default().into();
        Some(
            div()
                .absolute()
                .size_full()
                .overflow_hidden()
                .when_some(old, |d, p| d.child(full(p)))
                .when_some(new, |d, p| {
                    d.child(div().absolute().size_full().child(full(p)).with_animation(
                        name,
                        Animation::new(Duration::from_millis(500)).with_easing(ease_in_out),
                        |d, t| d.opacity(t),
                    ))
                })
                .child(div().absolute().size_full().bg(rgba(0x0b0c0e73)))
                .child(shade(90., 0x0b0c0ee6, 0x0b0c0e33))
                .child(shade(0., 0x0b0c0ef2, 0x0b0c0e33)),
        )
    }

    fn chosen(&self) -> Option<Item> {
        self.chosen
            .clone()
            .or_else(|| self.rows.iter().find_map(|r| r.ready()?.first().cloned()))
    }

    fn trouble(&self, e: Error, cx: &mut Context<Self>) -> Div {
        v_flex()
            .p_6()
            .gap_4()
            .items_start()
            .child(ui::line(
                "triangle-alert",
                theme::bad(),
                crate::connect::explain(e, &self.session.server.name),
            ))
            .child(
                ui::primary("again", cx)
                    .label("Try again")
                    .on_click(cx.listener(|this, _, _, cx| this.arrive(cx))),
            )
    }

    /// Puts a card on the watchlist or takes it off. It shows under the mouse,
    /// on what is on the list, and always on the page of the watchlist.
    fn keep_button(&self, i: &Item, cx: &mut Context<Self>) -> Div {
        let (icon, tip) = match i.liked() {
            true => ("bookmark-check", "Take it off the watchlist"),
            false => ("bookmark-plus", "Put it on the watchlist"),
        };
        let here = self.page == Page::Watchlist;
        let item = i.clone();
        div()
            .absolute()
            .top(px(6.))
            .left(px(6.))
            .rounded(px(18.))
            .bg(rgba(0x000000c0))
            .when(!here && !i.liked(), |d| {
                d.opacity(0.).group_hover("card", |s| s.opacity(1.))
            })
            .child(
                ui::round("keep", icon, tip, cx)
                    .size(px(36.))
                    // Elsewhere the keyboard finds it on the page of the item.
                    .tab_stop(here)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.like(&item, cx)
                    })),
            )
    }

    fn card(
        &self,
        id: impl Into<ElementId>,
        i: &Item,
        shape: Shape,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (w, h) = if shape == Shape::Poster {
            POSTER
        } else {
            STILL
        };
        let episode = i.kind == Kind::Episode;
        let second = match i.kind {
            Kind::Episode => match i.progress() {
                Some(_) => format!("{}  {}", i.code(), left(i)),
                None => format!("{}  {}", i.code(), i.name),
            },
            Kind::Season => i.name.clone(),
            _ if i.progress().is_some() => left(i),
            _ => match (i.user_data.unplayed_item_count, i.year) {
                (Some(n), _) if n > 0 => format!("{n} to watch"),
                (_, Some(y)) => y.to_string(),
                _ => String::new(),
            },
        };
        let tip: SharedString = match (episode, second.is_empty()) {
            (true, _) => format!("Play {}, {second}", i.title()).into(),
            (_, true) => i.title().to_owned().into(),
            _ => format!("{}, {second}", i.title()).into(),
        };
        let path = i.picture(shape).or_else(|| {
            i.picture(if shape == Shape::Poster {
                Shape::Still
            } else {
                Shape::Poster
            })
        });
        let (a, b) = (i.clone(), i.clone());
        v_flex()
            .id(id)
            .group("card")
            .w(px(w))
            .flex_shrink_0()
            .gap_2()
            .cursor_pointer()
            .rounded(px(8.))
            .tab_index(0)
            .focus_visible(|s| s.bg(theme::glass_hover()))
            .aria_label(tip.clone())
            .child(
                ui::art(&self.pictures, path, cx)
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(8.))
                    .border_2()
                    .border_color(rgba(0xffffff00))
                    .group_hover("card", |s| s.border_color(theme::text()))
                    .when_some(i.progress(), |d, p| d.child(ui::progress(p)))
                    .when(i.kind != Kind::BoxSet, |d| d.child(self.keep_button(i, cx)))
                    .when(i.user_data.played, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .size(px(24.))
                                .rounded(px(12.))
                                .bg(rgba(0x000000c0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(ui::icon("check").size(px(16.))),
                        )
                    }),
            )
            .child(
                v_flex()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i.title().to_owned()),
                    )
                    .child(
                        div()
                            .truncate()
                            .h(px(20.))
                            .text_size(px(ts::SMALL))
                            .text_color(theme::text_2())
                            .child(second),
                    ),
            )
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| this.rest_on(&a, *on, cx)))
            .on_click(cx.listener(move |this, _, w, cx| this.open(b.clone(), w, cx)))
    }

    fn slide(&mut self, h: &ScrollHandle, by: f32, cx: &mut Context<Self>) {
        let step = (h.bounds().size.width - px(160.)).max(px(200.)) * by;
        let x = (h.offset().x - step).clamp(-h.max_offset().x.abs(), px(0.));
        let mut m = Motion::at(0.);
        m.go(1., TRAVEL);
        self.glide = Some((h.clone(), h.offset().x.into(), x.into(), m));
        cx.notify();
    }

    /// Moves the row that is on its way a little further.
    fn glide(&mut self, window: &Window) {
        if let Some((h, from, to, m)) = &self.glide {
            h.set_offset(point(px(from + (to - from) * m.now()), h.offset().y));
            if m.moving() {
                window.request_animation_frame();
            } else {
                self.glide = None;
            }
        }
    }

    /// A title and cards beside each other, with arrows when there are more.
    fn row(
        &self,
        id: &'static str,
        title: &'static str,
        h: &ScrollHandle,
        cards: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let (at, end) = (-h.offset().x, h.max_offset().x.abs());
        let arrow = |side: &str, icon: &str, tip: &str, by: f32, cx: &mut Context<Self>| {
            let h = h.clone();
            ui::round(SharedString::from(format!("{id}-{side}")), icon, tip, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.slide(&h, by, cx)))
        };
        v_flex()
            .pt_5()
            .flex_shrink_0()
            .child(
                h_flex()
                    .px_6()
                    .h(px(40.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(ts::SECTION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(at > px(1.), |d| {
                        d.child(arrow("left", "chevron-left", "Back in the row", -1., cx))
                    })
                    .when(end > px(1.) && at < end - px(1.), |d| {
                        d.child(arrow("right", "chevron-right", "More in the row", 1., cx))
                    }),
            )
            .child(
                h_flex()
                    .id(id)
                    .items_start()
                    .w_full()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(h)
                    .px_6()
                    .pt_2()
                    .gap_4()
                    .children(cards),
            )
    }

    /// Everybody worth a card, once the server has told.
    fn cast(&self, d: &Detail, most: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let all = d.item.people.iter().filter(|p| p.on_screen());
        all.take(most)
            .enumerate()
            .map(|(k, p)| self.person(k, p, cx).into_any_element())
            .collect()
    }

    fn person(&self, k: usize, p: &Person, cx: &mut Context<Self>) -> impl IntoElement {
        let who = p.clone();
        let tip: SharedString = format!("Films and shows with {}", p.name).into();
        let role = match p.kind.as_deref() {
            Some("Director") => "Director".to_owned(),
            _ => p.role.clone().unwrap_or_default(),
        };
        v_flex()
            .id(("person", k))
            .group("person")
            .w(px(120.))
            .flex_shrink_0()
            .gap_2()
            .rounded(px(8.))
            .cursor_pointer()
            .tab_index(0)
            .focus_visible(|s| s.bg(theme::glass_hover()))
            .aria_label(tip.clone())
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .on_click(cx.listener(move |this, _, _, cx| this.open_person(&who, cx)))
            .child(
                match p.picture() {
                    None => ui::face(),
                    path => ui::art(&self.pictures, path, cx),
                }
                .w(px(120.))
                .h(px(160.))
                .rounded(px(8.))
                .border_2()
                .border_color(rgba(0xffffff00))
                .group_hover("person", |s| s.border_color(theme::text())),
            )
            .child(
                v_flex()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(p.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .h(px(20.))
                            .text_size(px(ts::SMALL))
                            .text_color(theme::text_2())
                            .child(role),
                    ),
            )
    }

    /// Under a film: who plays in it, and what is like it.
    fn below(&self, d: &Detail, cx: &mut Context<Self>) -> Div {
        let actors = self.cast(d, 24, cx);
        let alike: Vec<_> = d
            .similar
            .iter()
            .enumerate()
            .map(|(k, i)| {
                self.card(("alike", k), i, Shape::Poster, cx)
                    .into_any_element()
            })
            .collect();
        v_flex()
            .when(!actors.is_empty(), |v| {
                v.child(self.row("cast", "Cast", &d.rows[0], actors, cx))
            })
            .when(!alike.is_empty(), |v| {
                v.child(self.row("like-this", "More like this", &d.rows[1], alike, cx))
            })
    }

    fn home(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut page = v_flex()
            .id("home-page")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scrolls[0])
            .pb_6();
        let ready = self.rows.iter().all(|r| r.ready().is_some());
        let empty = ready
            && self
                .rows
                .iter()
                .all(|r| r.ready().is_some_and(|l| l.is_empty()));
        if let Some(Load::Bad(e)) = self.rows.iter().find(|r| matches!(r, Load::Bad(_))) {
            page = page.child(self.trouble(*e, cx));
        }
        if empty {
            return page.child(
                v_flex()
                    .p_6()
                    .gap_2()
                    .child(ui::title("Nothing here yet"))
                    .child(div().text_color(theme::text_2()).child(
                        "This account sees no films or shows. The owner of the server can add a library or give access.",
                    )),
            );
        }
        let tall = self.tall(window, cx);
        let hero = v_flex()
            .h(px((tall * 0.44).clamp(230., 460.)))
            .px_6()
            .pb_6()
            .justify_end()
            .flex_shrink_0();
        page = page.child(match self.chosen() {
            None => hero,
            Some(i) => {
                let sub = match i.kind {
                    Kind::Episode => format!("{}  {}", i.code(), i.name),
                    _ => facts(&i),
                };
                let (a, b) = (i.clone(), i.clone());
                let started = i.progress().is_some();
                hero.child(ui::title(i.title().to_owned()).max_w(px(720.)).truncate())
                    .child(
                        div()
                            .mt_1()
                            .h(px(20.))
                            .text_color(theme::text_2())
                            .truncate()
                            .child(sub),
                    )
                    // Always two lines high, so the buttons stay in place.
                    .child(
                        div()
                            .mt_2()
                            .h(px(44.))
                            .max_w(px(620.))
                            .overflow_hidden()
                            .line_height(px(22.))
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(plain(i.overview.as_deref().unwrap_or(""))),
                    )
                    .child(
                        h_flex()
                            .mt_4()
                            .gap_2()
                            .child(match i.kind {
                                Kind::Series | Kind::Season => ui::primary("hero-go", cx)
                                    .label("Open")
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.open(a.clone(), w, cx)
                                    })),
                                _ => ui::primary("hero-go", cx)
                                    .icon(ui::icon("play"))
                                    .label(if started { "Resume" } else { "Play" })
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.play(a.clone(), None, w, cx)
                                    })),
                            })
                            .when(matches!(i.kind, Kind::Movie | Kind::Episode), |d| {
                                d.child(
                                    ui::quiet("hero-more", cx)
                                        .label(if i.kind == Kind::Movie {
                                            "About the film"
                                        } else {
                                            "All episodes"
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_details(b.clone(), cx)
                                        })),
                                )
                            }),
                    )
            }
        });
        for (n, (row, title, id)) in ROWS.into_iter().enumerate() {
            if row == Row::Watchlist {
                continue;
            }
            let shape = match row {
                Row::Resume | Row::Next => Shape::Still,
                _ => Shape::Poster,
            };
            let cards: Vec<AnyElement> = match &self.rows[n] {
                Load::Ready(l) if l.is_empty() => continue,
                Load::Bad(_) => continue,
                Load::Ready(l) => l
                    .iter()
                    .enumerate()
                    .map(|(k, i)| self.card((id, k), i, shape, cx).into_any_element())
                    .collect(),
                Load::Wait => (0..8).map(|_| ghost(shape).into_any_element()).collect(),
            };
            page = page.child(self.row(id, title, &self.slides[n], cards, cx));
        }
        page
    }

    fn grid(
        &self,
        id: &'static str,
        list: &List,
        n: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let l = match list {
            Load::Bad(e) => return self.trouble(*e, cx).into_any_element(),
            Load::Wait => {
                return h_flex()
                    .p_6()
                    .gap_4()
                    .flex_wrap()
                    .overflow_hidden()
                    .children((0..18).map(|_| ghost(Shape::Poster)))
                    .into_any_element()
            }
            Load::Ready(l) if l.is_empty() => {
                let words = "This account sees nothing here.";
                return div()
                    .p_6()
                    .text_color(theme::text_2())
                    .child(words)
                    .into_any_element();
            }
            Load::Ready(l) => self.sifted[n]
                .clone()
                .unwrap_or_else(|| Arc::new(self.sifts[n].apply(l))),
        };
        let tools = self.grid_tools(n, l.len(), cx);
        if l.is_empty() {
            return v_flex()
                .child(tools)
                .child(
                    v_flex()
                        .p_6()
                        .gap_4()
                        .items_start()
                        .child(
                            div()
                                .text_color(theme::text_2())
                                .child("Nothing here fits these filters."),
                        )
                        .child(ui::primary("clear", cx).label("Show everything").on_click(
                            cx.listener(move |this, _, _, cx| this.sift(n, Sift::default(), cx)),
                        )),
                )
                .into_any_element();
        }
        v_flex()
            .size_full()
            .child(tools)
            .child(self.tiles(id, l, &self.grids[n], window, cx))
            .into_any_element()
    }

    /// Any number of posters. Only the rows on screen are made.
    fn tiles(
        &self,
        id: &'static str,
        l: Arc<Vec<Item>>,
        handle: &UniformListScrollHandle,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // As many as fit; what is left over goes between them.
        let room = f32::from(window.viewport_size().width) - 48.;
        let across = (((room + 16.) / (POSTER.0 + 16.)) as usize).max(1);
        let list = uniform_list(
            id,
            l.len().div_ceil(across),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|r| {
                        let from = r * across;
                        let some = &l[from..(from + across).min(l.len())];
                        h_flex()
                            .w_full()
                            .px_6()
                            .pt_4()
                            .h(px(POSTER.1 + 72.))
                            .items_start()
                            .gap_4()
                            .children(
                                some.iter()
                                    .enumerate()
                                    .map(|(k, i)| this.card((id, from + k), i, Shape::Poster, cx)),
                            )
                    })
                    .collect()
            }),
        )
        .size_full();
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(list.track_scroll(handle))
            .vertical_scrollbar(handle)
    }

    fn collections(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let l = match &self.collections {
            Load::Bad(e) => return self.trouble(*e, cx).into_any_element(),
            Load::Wait => Arc::default(),
            Load::Ready(l) => l.clone(),
        };
        let words = match l.len() {
            0 => String::new(),
            1 => "1 collection".into(),
            n => format!("{n} collections"),
        };
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .h(px(52.))
                    .px_6()
                    .flex_shrink_0()
                    .text_color(theme::text_2())
                    .child(words),
            )
            .child(self.tiles("collections", l, &self.grids[2], window, cx))
            .into_any_element()
    }

    /// Everything of one person or one collection.
    fn shelf(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.shelves[id];
        let l = match &s.items {
            Load::Bad(e) => return self.trouble(*e, cx).into_any_element(),
            Load::Wait => None,
            Load::Ready(l) => Some(l.clone()),
        };
        let words = match l.as_ref().map(|l| l.len()) {
            None => String::new(),
            Some(0) => "Nothing you can see on this server".into(),
            Some(1) => "1 title on this server".into(),
            Some(n) => format!("{n} titles on this server"),
        };
        let about = s.about.as_deref().map(plain).unwrap_or_default();
        // As high as the photo from the start: the words come later.
        let head = h_flex()
            .px_6()
            .pt_4()
            .pb_2()
            .gap_5()
            .items_start()
            .flex_shrink_0()
            .when(s.person, |d| {
                d.child(
                    match &s.photo {
                        None => ui::face(),
                        path => ui::art(&self.pictures, path.clone(), cx),
                    }
                    .w(px(120.))
                    .h(px(160.))
                    .flex_shrink_0()
                    .rounded(px(8.)),
                )
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .when(s.person, |d| d.h(px(160.)))
                    .gap_2()
                    .child(ui::title(s.name.clone()))
                    .child(div().h(px(20.)).text_color(theme::text_2()).child(words))
                    .when(!about.is_empty(), |d| {
                        d.child(
                            div()
                                .max_w(px(760.))
                                .line_clamp(4)
                                .text_ellipsis()
                                .child(about),
                        )
                    }),
            );
        let mut page = v_flex()
            .id("shelf")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&s.scroll)
            .pb_6()
            .child(head);
        if l.is_none() {
            page = page.child(
                h_flex()
                    .px_6()
                    .pt_4()
                    .gap_4()
                    .overflow_hidden()
                    .children((0..8).map(|_| ghost(Shape::Poster))),
            );
        }
        let l = l.unwrap_or_default();
        for episodes in [false, true] {
            let shape = match episodes {
                true => Shape::Still,
                false => Shape::Poster,
            };
            let some: Vec<_> = l
                .iter()
                .filter(|i| (i.kind == Kind::Episode) == episodes)
                .map(|i| {
                    let id = SharedString::from(format!("shelf-{}", i.id));
                    self.card(id, i, shape, cx)
                })
                .collect();
            if some.is_empty() {
                continue;
            }
            page = page
                .when(episodes, |p| p.child(section("Single episodes")))
                .child(
                    h_flex()
                        .px_6()
                        .when(!episodes, |d| d.pt_4())
                        .gap_4()
                        .items_start()
                        .flex_wrap()
                        .children(some),
                );
        }
        div()
            .size_full()
            .child(page)
            .vertical_scrollbar(&s.scroll)
            .into_any_element()
    }

    /// What somebody wants to watch, or ideas for a first list.
    fn watchlist(&self, cx: &mut Context<Self>) -> AnyElement {
        let list = match &self.rows[WATCHLIST] {
            Load::Bad(e) => return self.trouble(*e, cx).into_any_element(),
            Load::Wait => {
                return h_flex()
                    .p_6()
                    .gap_4()
                    .flex_wrap()
                    .overflow_hidden()
                    .children((0..8).map(|_| ghost(Shape::Poster)))
                    .into_any_element()
            }
            Load::Ready(l) => l.clone(),
        };
        let cards = |from: &str, l: &[Item], episodes: bool, cx: &mut Context<Self>| {
            let shape = match episodes {
                true => Shape::Still,
                false => Shape::Poster,
            };
            let l: Vec<_> = l
                .iter()
                .filter(|i| (i.kind == Kind::Episode) == episodes)
                .map(|i| self.card(SharedString::from(format!("{from}-{}", i.id)), i, shape, cx))
                .collect();
            (!l.is_empty()).then(|| {
                h_flex()
                    .px_6()
                    .gap_4()
                    .items_start()
                    .flex_wrap()
                    .children(l)
            })
        };
        let mut page = v_flex()
            .id("watchlist-page")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scrolls[4])
            .pb_6();
        if list.is_empty() {
            // As high as the row of posters that takes its place.
            page = page.child(
                v_flex()
                    .h(px(52. + POSTER.1 + 48.))
                    .flex_shrink_0()
                    .px_6()
                    .gap_2()
                    .items_center()
                    .justify_center()
                    .text_center()
                    .child(
                        ui::icon("bookmark")
                            .size(px(40.))
                            .text_color(theme::text_2()),
                    )
                    .child(ui::title("Your watchlist is empty"))
                    .child(div().max_w(px(480.)).text_color(theme::text_2()).child(
                        "Keep films and shows here for later. Press the bookmark on one, here or on its own page.",
                    )),
            );
        }
        for (title, episodes) in [("Films and shows", false), ("Episodes", true)] {
            if let Some(row) = cards("list", &list, episodes, cx) {
                page = page.child(section(title)).child(row);
            }
        }
        let ideas = match &self.suggestions {
            Load::Ready(l) => cards("idea", l, false, cx),
            _ => None,
        };
        if let Some(row) = ideas {
            page = page
                .child(section("Best rated, still to watch").pt_8())
                .child(row);
        }
        div()
            .size_full()
            .child(page)
            .vertical_scrollbar(&self.scrolls[4])
            .into_any_element()
    }

    fn sift(&mut self, n: usize, s: Sift, cx: &mut Context<Self>) {
        self.sifts[n] = s;
        self.sifted[n] = None;
        self.grids[n].scroll_to_item(0, ScrollStrategy::Top);
        self.turn += 1;
        cx.notify();
    }

    /// Sorting and filters above a grid, and how many are left.
    fn grid_tools(&self, n: usize, left: usize, cx: &mut Context<Self>) -> Div {
        let now = &self.sifts[n];
        let list = if n == 0 { &self.films } else { &self.shows };
        let mut genres: Vec<String> = list.ready().map_or(vec![], |l| {
            l.iter().flat_map(|i| i.genres.clone()).collect()
        });
        genres.sort();
        genres.dedup();
        let what = match (n, left) {
            (0, 1) => "film",
            (0, _) => "films",
            (_, 1) => "show",
            _ => "shows",
        };
        let menu = |id: &'static str,
                    icon: &str,
                    words: String,
                    choices: Vec<(SharedString, bool, Sift)>,
                    cx: &mut Context<Self>| {
            let this = cx.entity().downgrade();
            tool(id, icon, words, cx).dropdown_menu(move |mut m, _, _| {
                m = m.min_w(px(200.)).max_h(px(420.)).scrollable(true);
                for (words, on, s) in &choices {
                    let (this, s) = (this.clone(), s.clone());
                    m = m.item(PopupMenuItem::new(words.clone()).checked(*on).on_click(
                        move |_, _, cx| {
                            let _ = this.update(cx, |this, cx| this.sift(n, s.clone(), cx));
                        },
                    ));
                }
                m
            })
        };
        let orders = ORDERS
            .iter()
            .map(|(o, words)| {
                let mut s = now.clone();
                s.order = *o;
                ((*words).into(), *o == now.order, s)
            })
            .collect();
        let of_genre = std::iter::once(None)
            .chain(genres.into_iter().map(Some))
            .map(|g| {
                let words = g.clone().unwrap_or("All genres".into());
                let on = g == now.genre;
                let mut s = now.clone();
                s.genre = g;
                (words.into(), on, s)
            })
            .collect();
        let order = ORDERS.iter().find(|o| o.0 == now.order).unwrap().1;
        let genre = now.genre.clone().unwrap_or("All genres".into());
        let mut other = now.clone();
        other.unwatched = !now.unwatched;
        h_flex()
            .h(px(52.))
            .px_6()
            .gap_2()
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .text_color(theme::text_2())
                    .child(format!("{left} {what}")),
            )
            .child(
                match now.unwatched {
                    true => ui::chip("unwatched", "Not watched", true, cx)
                        .icon(ui::icon("check").size(px(16.)))
                        .tooltip("Show watched ones too"),
                    false => tool("unwatched", "eye-off", "Not watched".into(), cx)
                        .tooltip("Hide what you have watched"),
                }
                .on_click(cx.listener(move |this, _, _, cx| this.sift(n, other.clone(), cx))),
            )
            .child(menu("genre", "list-filter", genre, of_genre, cx))
            .child(menu(
                "order",
                "arrow-down-up",
                format!("Sort: {order}"),
                orders,
                cx,
            ))
    }

    /// Films and shows first, then episodes with their own pictures.
    fn results(&self, list: &List, cx: &mut Context<Self>) -> AnyElement {
        let l = match list {
            Load::Bad(e) => return self.trouble(*e, cx).into_any_element(),
            Load::Wait => {
                return h_flex()
                    .p_6()
                    .gap_4()
                    .overflow_hidden()
                    .children((0..8).map(|_| ghost(Shape::Poster)))
                    .into_any_element()
            }
            Load::Ready(l) => l.clone(),
        };
        if l.is_empty() {
            return div()
                .p_6()
                .text_color(theme::text_2())
                .child("Nothing fits these words.")
                .into_any_element();
        }
        let mut page = v_flex()
            .id("results")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scrolls[1])
            .pb_6();
        for (title, episodes, shape) in [
            ("Films and shows", false, Shape::Poster),
            ("Episodes", true, Shape::Still),
        ] {
            let some: Vec<_> = l
                .iter()
                .filter(|i| (i.kind == Kind::Episode) == episodes)
                .map(|i| {
                    let id = SharedString::from(format!("found-{}", i.id));
                    self.card(id, i, shape, cx)
                })
                .collect();
            if !some.is_empty() {
                page = page.child(section(title)).child(
                    h_flex()
                        .px_6()
                        .gap_4()
                        .items_start()
                        .flex_wrap()
                        .children(some),
                );
            }
        }
        div()
            .size_full()
            .child(page)
            .vertical_scrollbar(&self.scrolls[1])
            .into_any_element()
    }

    fn choose(&mut self, show: &str, audio: bool, key: Option<String>, cx: &mut Context<Self>) {
        fn one(c: &mut Choice, audio: bool) -> &mut Option<String> {
            match audio {
                true => &mut c.audio,
                false => &mut c.subtitles,
            }
        }
        let Some(c) = self.details.get_mut(show).and_then(|d| d.choice.as_mut()) else {
            return;
        };
        let before = std::mem::replace(one(c, audio), key.clone());
        let (a, b) = (show.to_owned(), show.to_owned());
        self.ask(
            cx,
            move |l| l.choose(&a, audio, key.as_deref()),
            move |this, r, _| {
                if let Err(e) = r {
                    let d = this.details.get_mut(&b);
                    if let Some(c) = d.and_then(|d| d.choice.as_mut()) {
                        *one(c, audio) = before;
                    }
                    this.complain(e);
                }
            },
        );
        cx.notify();
    }

    /// The sound or the subtitles of a whole show, or of a film.
    fn language_menu(
        &self,
        show: &str,
        d: &Detail,
        audio: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (id, icon, what) = match audio {
            true => ("show-audio", "audio-lines", "Audio"),
            false => ("show-subtitles", "captions", "Subtitles"),
        };
        let now = d.choice.as_ref().and_then(|c| match audio {
            true => c.audio.clone(),
            false => c.subtitles.clone(),
        });
        let words = match now.as_deref() {
            None => what.to_owned(),
            Some("no") => "Off".into(),
            Some(k) => lang::name(lang::of(k)),
        };
        // A track without a language, chosen in the player.
        let words = if words.is_empty() {
            "Chosen track".into()
        } else {
            words
        };
        let whole = match d.item.kind {
            Kind::Series => "show",
            _ => "film",
        };
        let tip = match &now {
            None => format!("{what} for this {whole}: as in Settings"),
            Some(_) => format!("{what} for this {whole}: {words}"),
        };
        let mut all: Vec<(String, Option<String>)> = vec![("As in Settings".into(), None)];
        if !audio {
            all.push(("Off".into(), Some("no".into())));
        }
        let codes = d.languages[usize::from(!audio)].iter();
        all.extend(codes.map(|c| (lang::name(c), Some(format!("{c}|")))));
        if now.is_some() && !all.iter().any(|a| a.0 == words) {
            all.push((words.clone(), now.clone()));
        }
        let chosen = now.is_some();
        let (this, show) = (cx.entity().downgrade(), show.to_owned());
        tool(id, icon, words.clone(), cx)
            .h(px(40.))
            .px(px(10.))
            .flex_1()
            .min_w_0()
            .when(chosen, |b| b.border_1().border_color(theme::text_2()))
            .disabled(d.choice.is_none())
            .tooltip(tip)
            .dropdown_menu(move |mut m, _, _| {
                m = m.min_w(px(200.)).max_h(px(420.)).scrollable(true);
                for (name, key) in &all {
                    let on = match key {
                        None => !chosen,
                        Some(_) => chosen && *name == words,
                    };
                    let (this, show, key) = (this.clone(), show.clone(), key.clone());
                    m = m.item(PopupMenuItem::new(name.clone()).checked(on).on_click(
                        move |_, _, cx| {
                            // The one that is on may be a certain track.
                            if !on {
                                let _ = this.update(cx, |this, cx| {
                                    this.choose(&show, audio, key.clone(), cx)
                                });
                            }
                        },
                    ));
                }
                m
            })
    }

    fn detail(&self, id: &str, window: &Window, cx: &mut Context<Self>) -> Div {
        let d = &self.details[id];
        let i = &d.item;
        let show = i.kind == Kind::Series;
        let wide = f32::from(window.viewport_size().width);
        let left = if show {
            (wide * 0.34).clamp(260., 460.)
        } else {
            620.
        };
        let next = d.to_play();
        let (a, b, c) = (i.clone(), i.clone(), next.clone());
        let label = match &next {
            None => String::new(),
            Some(n) => {
                let verb = if n.progress().is_some() {
                    "Resume"
                } else {
                    "Play"
                };
                format!("{verb} {}", n.code()).trim().to_owned()
            }
        };
        let started = next
            .as_ref()
            .and_then(|n| n.progress().map(|_| n.position()));
        let tall = self.tall(window, cx);
        let poster = |w: f32, cx: &mut Context<Self>| {
            ui::art(&self.pictures, i.picture(Shape::Poster), cx)
                .w(px(w))
                .h(px(w * 1.5))
                .flex_shrink_0()
                .rounded(px(12.))
        };
        let about = v_flex()
            .when(show, |v| {
                // The text column of a show. A film scrolls as one page.
                v.w(px(left)).h_full().px_6().py_6()
            })
            .when(!show, |v| v.flex_1().min_w_0().max_w(px(760.)))
            .when(show && tall > 700., |v| {
                v.child(poster(show_poster(tall, left - 48.), cx).mb_5())
            })
            .child(ui::title(i.name.clone()))
            .child(
                div()
                    .mt_2()
                    .min_h(px(20.))
                    .text_color(theme::text_2())
                    .child(facts(i)),
            )
            // One main action, where it goes on, then the small ones.
            .child(
                v_flex()
                    .mt_5()
                    .w_full()
                    .max_w(px(340.))
                    .min_h(px(48.))
                    .when_some(c, |d, n| {
                        d.child(
                            ui::primary("play", cx)
                                .w_full()
                                .h(px(48.))
                                .rounded(gpui_kit::component::button::ButtonRounded::Size(px(24.)))
                                .icon(ui::icon("play"))
                                .label(label)
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.play(n.clone(), None, w, cx)
                                })),
                        )
                    })
                    .when_some(started, |d, at| {
                        let n = next.as_ref().unwrap();
                        d.child(
                            div()
                                .mt_2()
                                .text_center()
                                .text_color(theme::text_2())
                                .child(format!(
                                    "Stopped at {}, {} left",
                                    ui::clock(at),
                                    ui::length(n.seconds() - at)
                                )),
                        )
                    })
                    .child(
                        h_flex()
                            .mt_3()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                ui::round(
                                    "like",
                                    if i.liked() {
                                        "bookmark-check"
                                    } else {
                                        "bookmark-plus"
                                    },
                                    if i.liked() {
                                        "On the watchlist. Take it off"
                                    } else {
                                        "Put it on the watchlist"
                                    },
                                    cx,
                                )
                                .bg(theme::glass())
                                .on_click(cx.listener(move |this, _, _, cx| this.like(&a, cx))),
                            )
                            .child(
                                ui::round(
                                    "played",
                                    if i.user_data.played {
                                        "circle-check"
                                    } else {
                                        "eye"
                                    },
                                    match (i.user_data.played, show) {
                                        (true, _) => "Watched. Mark as not watched",
                                        (false, true) => "Mark every episode as watched",
                                        (false, false) => "Mark as watched",
                                    },
                                    cx,
                                )
                                .bg(theme::glass())
                                .on_click(cx.listener(move |this, _, _, cx| this.mark(&b, cx))),
                            )
                            .child(div().flex_1())
                            .when_some(next.clone().filter(|_| started.is_some()), |d, n| {
                                d.child(
                                    ui::quiet("start-over", cx)
                                        .bg(rgba(0xffffff00))
                                        .h(px(40.))
                                        .icon(ui::icon("rotate-ccw"))
                                        .label("From the start")
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.play(n.clone(), Some(0.), w, cx)
                                        })),
                                )
                            }),
                    ),
            )
            .child(
                h_flex()
                    .mt_3()
                    .w_full()
                    .max_w(px(340.))
                    .gap_2()
                    .flex_wrap()
                    .child(self.language_menu(id, d, true, cx))
                    .child(self.language_menu(id, d, false, cx))
                    .when(show && i.people.iter().any(Person::on_screen), |r| {
                        let button = match d.cast {
                            true => ui::chip("cast", "Cast", true, cx)
                                .icon(ui::icon("check").size(px(16.)))
                                .tooltip("Back to the episodes"),
                            false => tool("cast", "users", "Cast".into(), cx)
                                .tooltip("Who is in it, in place of the episodes"),
                        };
                        let id = i.id.clone();
                        r.child(
                            button
                                .h(px(40.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(d) = this.details.get_mut(&id) {
                                        d.cast = !d.cast;
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(!show, |v| {
                v.child(
                    div()
                        .mt_3()
                        .min_h(px(20.))
                        .text_color(theme::text_2())
                        .child(i.quality()),
                )
            })
            .when_some(i.overview.clone(), |d, o| {
                d.child(
                    div()
                        .mt_5()
                        .text_size(px(15.))
                        .line_height(px(24.))
                        .child(plain(&o)),
                )
            });
        if show {
            return h_flex()
                .size_full()
                .items_start()
                .child(
                    div()
                        .id("about")
                        .h_full()
                        .flex_shrink_0()
                        .overflow_y_scroll()
                        .child(about.h_auto()),
                )
                .child(match d.cast {
                    true => self.cast_page(d, cx),
                    false => self.episodes(id, d, cx),
                });
        }
        let narrow = wide < 900.;
        let page = v_flex()
            .id("film")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scrolls[2])
            .pb_6()
            .child(
                h_flex()
                    .p_6()
                    .gap_8()
                    .items_start()
                    .flex_shrink_0()
                    .child(poster(if narrow { 180. } else { 280. }, cx))
                    .child(about),
            )
            .child(self.below(d, cx));
        div()
            .size_full()
            .child(page)
            .vertical_scrollbar(&self.scrolls[2])
    }

    /// Back to the episodes. Was the cast open?
    fn shut_cast(&mut self, cx: &mut Context<Self>) -> bool {
        let Page::Item(id) = &self.page else {
            return false;
        };
        let d = self.details.get_mut(id);
        let open = d.is_some_and(|d| std::mem::take(&mut d.cast));
        if open {
            cx.notify();
        }
        open
    }

    /// The cast of a show, where its episodes were.
    fn cast_page(&self, d: &Detail, cx: &mut Context<Self>) -> Div {
        let back = tool("to-episodes", "x", "Episodes".into(), cx)
            .tooltip("Back to the episodes (Esc)")
            .on_click(cx.listener(|this, _, _, cx| {
                this.shut_cast(cx);
            }));
        let head = h_flex()
            .h(px(40.))
            .mb_3()
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .text_size(px(ts::SECTION))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Cast"),
            )
            .child(back);
        let people = h_flex()
            .id("cast-page")
            .size_full()
            .items_start()
            .content_start()
            .flex_wrap()
            .gap_4()
            .pb_6()
            .overflow_y_scroll()
            .track_scroll(&d.rows[0])
            .children(self.cast(d, 60, cx));
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .pt_4()
            .pr_4()
            .child(head)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(people)
                    .vertical_scrollbar(&d.rows[0]),
            )
    }

    fn episodes(&self, id: &str, d: &Detail, cx: &mut Context<Self>) -> Div {
        let page = v_flex().flex_1().min_w_0().h_full().pt_4().pr_4();
        let all = match &d.episodes {
            Load::Bad(e) => return page.child(self.trouble(*e, cx)),
            Load::Wait => {
                return page.child(v_flex().pt(px(48.)).children((0..6).map(|_| {
                    h_flex().h(px(EPISODE)).px_3().child(
                        div()
                            .w(px(160.))
                            .h(px(90.))
                            .rounded(px(8.))
                            .bg(theme::glass()),
                    )
                })))
            }
            Load::Ready(l) => l,
        };
        let shown = d.shown();
        let mut seasons: Vec<(Option<i64>, String, bool)> = vec![];
        for e in all.iter() {
            match seasons.last_mut() {
                Some(s) if s.0 == e.season => s.2 &= e.user_data.played,
                _ => {
                    let name = match e.season {
                        Some(0) => "Specials".into(),
                        Some(n) => format!("Season {n}"),
                        None => e.season_name.clone().unwrap_or_else(|| "Other".into()),
                    };
                    seasons.push((e.season, name, e.user_data.played));
                }
            }
        }
        let next = d.to_play().map(|n| n.id);
        let show = id.to_owned();
        let place = seasons.iter().position(|s| s.0 == d.season).unwrap_or(0);
        let (first, last) = (place == 0, place + 1 >= seasons.len());
        let many = seasons.len() > 1;
        let step = |by: i64| {
            let (to, show) = (
                seasons
                    .get((place as i64 + by).max(0) as usize)
                    .map(|s| s.0),
                id.to_owned(),
            );
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                if let Some(s) = to {
                    this.show_season(&show, s, cx);
                }
            })
        };
        let (earlier, later) = (step(-1), step(1));
        let season = d.this_season();
        let goal = d.goal.clone();
        let count = match shown.len() {
            1 => "1 episode".into(),
            n => format!("{n} episodes"),
        };
        page.child(
            h_flex()
                .flex_shrink_0()
                .pb_2()
                .gap_1()
                .child(
                    h_flex()
                        .id("seasons")
                        .flex_1()
                        .min_w_0()
                        .overflow_x_scroll()
                        .track_scroll(&d.strip)
                        .gap_1()
                        .children(seasons.iter().cloned().map(|(s, name, seen)| {
                            let show = show.clone();
                            ui::chip(
                                SharedString::from(format!("season-{s:?}")),
                                name.clone(),
                                s == d.season,
                                cx,
                            )
                            .when(seen, |b| {
                                b.icon(ui::icon("check").size(px(14.)))
                                    .tooltip(format!("{name}, all watched"))
                            })
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.show_season(&show, s, cx)),
                            )
                        })),
                )
                .when(many, |d| {
                    d.child(
                        ui::round("season-before", "chevron-left", "Season before", cx)
                            .disabled(first)
                            .on_click(earlier),
                    )
                    .child(
                        ui::round("season-after", "chevron-right", "Season after", cx)
                            .disabled(last)
                            .on_click(later),
                    )
                }),
        )
        .child(
            h_flex()
                .h(px(44.))
                .px_3()
                .gap_2()
                .flex_shrink_0()
                .child(match &self.goto_error {
                    Some(e) => ui::line("triangle-alert", theme::bad(), e.clone()).flex_1(),
                    None => div()
                        .flex_1()
                        .text_size(px(ts::SMALL))
                        .text_color(theme::text_2())
                        .child(count),
                })
                .when(all.len() > 12, |d| {
                    d.child(
                        div().w(px(160.)).child(
                            Styled::h(Input::new(&self.goto), px(36.))
                                .aria_label("Go to episode, like 512 or s2 e4")
                                .cleanable(true),
                        ),
                    )
                })
                .when_some(season, |d, s| {
                    let (a, b) = (s.clone(), s.clone());
                    d.child(
                        ui::round(
                            "season-like",
                            if s.liked() {
                                "bookmark-check"
                            } else {
                                "bookmark-plus"
                            },
                            if s.liked() {
                                "Take this season off the watchlist"
                            } else {
                                "Put this season on the watchlist"
                            },
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.like(&a, cx))),
                    )
                    .child(
                        ui::round(
                            "season-seen",
                            if s.user_data.played {
                                "circle-check"
                            } else {
                                "circle"
                            },
                            if s.user_data.played {
                                "Mark the whole season as not watched"
                            } else {
                                "Mark the whole season as watched"
                            },
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.mark(&b, cx))),
                    )
                }),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .pb_2()
                .child(
                    uniform_list(
                        "episodes",
                        shown.len(),
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            range
                                .filter_map(|k| shown.get(k))
                                .map(|e| {
                                    this.episode(
                                        e,
                                        next.as_ref() == Some(&e.id),
                                        goal.as_ref() == Some(&e.id),
                                        cx,
                                    )
                                })
                                .collect()
                        }),
                    )
                    .track_scroll(&d.list)
                    .size_full(),
                )
                .vertical_scrollbar(&d.list)
                .with_animation(
                    SharedString::from(format!("season-{id}-{:?}", d.season)),
                    motion::arrive(QUICK),
                    |d, t| d.opacity(t),
                ),
        )
    }

    fn show_season(&mut self, show: &str, season: Option<i64>, cx: &mut Context<Self>) {
        if let Some(d) = self.details.get_mut(show) {
            d.season = season;
            d.goal = None;
            d.find_place = true;
            d.settle();
            cx.notify();
        }
    }

    /// Jumps to the episode typed in the box: "512", or "s2 e4".
    fn go_to(&mut self, cx: &mut Context<Self>) {
        let words = self.goto.read(cx).value().trim().to_owned();
        self.goto_error = None;
        cx.notify();
        let Page::Item(id) = &self.page else { return };
        let Some(d) = self.details.get_mut(id) else {
            return;
        };
        d.goal = None;
        if words.is_empty() {
            return;
        }
        let l = d.episodes.ready().cloned().unwrap_or_default();
        match find_episode(&l, &words) {
            Some(e) => {
                d.season = e.season;
                d.goal = Some(e.id.clone());
                let place = d.shown().iter().position(|s| s.id == e.id);
                d.list
                    .scroll_to_item(place.unwrap_or(0), ScrollStrategy::Center);
                d.show_chip();
            }
            None => self.goto_error = Some("No such episode. Try 512, or s2 e4.".into()),
        }
    }

    fn episode(&self, e: &Item, next: bool, goal: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let (a, b, c) = (e.clone(), e.clone(), e.clone());
        let id = |s: &str| SharedString::from(format!("{s}-{}", e.id));
        let number = e.number.map(|n| format!("{n}. ")).unwrap_or_default();
        let mut facts = vec![];
        if next {
            facts.push("Next to watch".to_owned());
        }
        if e.seconds() > 0. {
            facts.push(match e.progress() {
                Some(_) => format!("{} left", ui::length(e.seconds() - e.position())),
                None => ui::length(e.seconds()),
            });
        }
        if e.user_data.played {
            facts.push("Watched".into());
        }
        h_flex()
            .id(id("ep"))
            .w_full()
            .h(px(EPISODE - 4.))
            .mb(px(4.))
            .px_3()
            .gap_4()
            .rounded(px(12.))
            .cursor_pointer()
            .tab_index(0)
            .when(next, |d| d.bg(theme::glass()))
            .border_2()
            .border_color(if goal {
                theme::text()
            } else {
                rgba(0xffffff00)
            })
            .hover(|s| s.bg(theme::glass_hover()))
            .focus_visible(|s| s.bg(theme::glass_hover()))
            .aria_label(format!("Play {number}{}", e.name))
            .child(
                ui::art(&self.pictures, e.picture(Shape::Still), cx)
                    .w(px(160.))
                    .h(px(90.))
                    .rounded(px(8.))
                    .flex_shrink_0()
                    .when_some(e.progress(), |d, p| d.child(ui::progress(p))),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{number}{}", e.name)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(ts::SMALL))
                            .text_color(theme::text_2())
                            .child(facts.join("  ·  ")),
                    )
                    .when_some(e.overview.as_ref(), |d, o| {
                        d.child(
                            div()
                                .mt_1()
                                .h(px(40.))
                                .overflow_hidden()
                                .text_size(px(ts::SMALL))
                                .text_color(theme::text_2())
                                .line_clamp(2)
                                .text_ellipsis()
                                .child(plain(o)),
                        )
                    }),
            )
            .child(
                ui::round(
                    id("like"),
                    if e.liked() {
                        "bookmark-check"
                    } else {
                        "bookmark-plus"
                    },
                    if e.liked() {
                        "Take it off the watchlist"
                    } else {
                        "Put it on the watchlist"
                    },
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.like(&a, cx);
                })),
            )
            .child(
                ui::round(
                    id("seen"),
                    if e.user_data.played {
                        "circle-check"
                    } else {
                        "circle"
                    },
                    if e.user_data.played {
                        "Mark as not watched"
                    } else {
                        "Mark as watched"
                    },
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.mark(&b, cx);
                })),
            )
            .on_click(cx.listener(move |this, _, w, cx| this.play(c.clone(), None, w, cx)))
    }

    /// A button that adds a language to a list.
    fn add_language(&self, audio: bool, now: &Languages, cx: &mut Context<Self>) -> AnyElement {
        let list = if audio { &now.audio } else { &now.subtitles };
        let left: Vec<_> = lang::ALL
            .iter()
            .filter(|l| !list.iter().any(|c| c == l.0[0]))
            .map(|l| (l.0[0], l.1))
            .collect();
        let this = cx.entity().downgrade();
        let id = if audio { "add-audio" } else { "add-subtitles" };
        tool(id, "plus", "Add a language".into(), cx)
            .dropdown_menu(move |mut m, _, _| {
                m = m.min_w(px(200.)).max_h(px(420.)).scrollable(true);
                for (code, name) in &left {
                    let (this, code) = (this.clone(), code.to_string());
                    m = m.item(PopupMenuItem::new(*name).on_click(move |_, _, cx| {
                        let code = code.clone();
                        settings::change(cx, move |s| s.languages.add(audio, code));
                        let _ = this.update(cx, |_, cx| cx.notify());
                    }));
                }
                m
            })
            .into_any_element()
    }

    /// The chosen languages in their order.
    fn languages(&self, audio: bool, now: &Languages, cx: &mut Context<Self>) -> Option<Div> {
        let list = if audio { &now.audio } else { &now.subtitles };
        if list.is_empty() {
            return None;
        }
        let what = if audio { "audio" } else { "subtitles" };
        let pills = list.iter().enumerate().map(|(n, code)| {
            let id = |k: &str| SharedString::from(format!("{what}-{k}-{code}"));
            let name = lang::name(code);
            h_flex()
                .h(px(40.))
                .pl(px(14.))
                .pr(px(2.))
                .gap_1()
                .rounded(px(20.))
                .bg(theme::glass())
                .child(
                    div()
                        .text_color(theme::text_2())
                        .child(format!("{}", n + 1)),
                )
                .child(
                    div()
                        .px_1()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.clone()),
                )
                .when(n > 0, |d| {
                    d.child(
                        ui::round(id("up"), "chevron-left", &format!("Prefer {name} more"), cx)
                            .size(px(36.))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                settings::change(cx, |s| s.languages.list(audio).swap(n - 1, n));
                                cx.notify();
                            })),
                    )
                })
                .child(
                    ui::round(id("off"), "x", &format!("Take {name} off"), cx)
                        .size(px(36.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            settings::change(cx, |s| {
                                s.languages.list(audio).remove(n);
                            });
                            cx.notify();
                        })),
                )
        });
        Some(h_flex().pb_4().gap_2().flex_wrap().children(pills))
    }

    /// What Esc does in the player.
    fn what_escape_does(&self, now: Escape, cx: &mut Context<Self>) -> AnyElement {
        let words = ESCAPES.iter().find(|e| e.0 == now).unwrap().1;
        let this = cx.entity().downgrade();
        tool("escape", "chevron-down", words.into(), cx)
            .dropdown_menu(move |mut m, _, _| {
                m = m.min_w(px(200.));
                for (how, words, _) in ESCAPES {
                    let this = this.clone();
                    m = m.item(PopupMenuItem::new(words).checked(how == now).on_click(
                        move |_, _, cx| {
                            settings::change(cx, |s| s.escape = how);
                            let _ = this.update(cx, |_, cx| cx.notify());
                        },
                    ));
                }
                m
            })
            .into_any_element()
    }

    /// When subtitles are shown.
    fn when_subtitles(&self, now: Show, cx: &mut Context<Self>) -> AnyElement {
        let words = SHOWS.iter().find(|s| s.0 == now).unwrap().1;
        let this = cx.entity().downgrade();
        tool("when-subtitles", "chevron-down", words.into(), cx)
            .dropdown_menu(move |mut m, _, _| {
                m = m.min_w(px(220.));
                for (show, words, _) in SHOWS {
                    let this = this.clone();
                    m = m.item(PopupMenuItem::new(words).checked(show == now).on_click(
                        move |_, _, cx| {
                            settings::change(cx, |s| s.languages.show = show);
                            let _ = this.update(cx, |_, cx| cx.notify());
                        },
                    ));
                }
                m
            })
            .into_any_element()
    }

    fn settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let now = settings::get(cx);
        let spoken = &now.languages;
        let audio_words = match spoken.audio.len() {
            0 => "Each video decides by itself. Add a language to decide for all.",
            1 => "Played when a video has it. If not, the video decides.",
            _ => "The first of these that a video has is played.",
        };
        let show = spoken.show;
        let waits = matches!(show, Show::Always | Show::Foreign) && spoken.subtitles.is_empty();
        let show_words = match waits {
            true => "Add a subtitle language below, until then each video decides.",
            false => SHOWS.iter().find(|s| s.0 == show).unwrap().2,
        };
        let read_words = match (spoken.subtitles.len(), show) {
            (0, _) => "The languages you like to read.",
            (_, Show::File | Show::Never) => "Not used with the choice above.",
            (1, _) => "Shown when a video has it. If not, the video decides.",
            _ => "The first of these that a video has is shown.",
        };
        let part = |words: &'static str| {
            div()
                .mt_8()
                .mb_2()
                .text_size(px(ts::SECTION))
                .font_weight(FontWeight::SEMIBOLD)
                .child(words)
        };
        // What it is, what it does, and the thing to change it with.
        let line = |name: SharedString, more: SharedString, control: AnyElement| {
            h_flex()
                .min_h(px(64.))
                .py_3()
                .gap_6()
                .border_t_1()
                .border_color(theme::glass())
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::MEDIUM).child(name))
                        .child(div().text_color(theme::text_2()).child(more)),
                )
                .child(div().flex_shrink_0().child(control))
        };
        let switch = |id: &'static str,
                      name: &'static str,
                      more: &'static str,
                      on: bool,
                      set: fn(&mut Settings, bool),
                      cx: &mut Context<Self>| {
            let s = Switch::new(id)
                .checked(on)
                .cursor_pointer()
                .accessibility_label(name)
                .on_change(cx.listener(move |_, on: &bool, _, cx| {
                    settings::change(cx, |s| set(s, *on));
                    cx.notify();
                }));
            line(name.into(), more.into(), s.into_any_element())
        };
        let quality = h_flex()
            .gap_1()
            .children(QUALITIES.iter().enumerate().map(|(n, q)| {
                ui::chip(("quality", n), q.name, now.quality == n, cx)
                    .tooltip(q.hint)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        settings::change(cx, |s| s.quality = n);
                        cx.notify();
                    }))
            }));
        let size = |id: &'static str, icon, tip, by: i32, cx: &mut Context<Self>| {
            let end = (now.subtitle_size + by).clamp(50, 200) == now.subtitle_size;
            ui::round(id, icon, tip, cx)
                .disabled(end)
                .on_click(cx.listener(move |_, _, _, cx| {
                    settings::change(cx, |s| {
                        s.subtitle_size = (s.subtitle_size + by).clamp(50, 200)
                    });
                    cx.notify();
                }))
        };
        let size = h_flex()
            .child(size("smaller", "minus", "Smaller", -10, cx))
            .child(
                div()
                    .w(px(64.))
                    .text_center()
                    .child(format!("{} %", now.subtitle_size)),
            )
            .child(size("bigger", "plus", "Bigger", 10, cx));
        let sample = div()
            .h(px(72.))
            .mb_3()
            .rounded(px(8.))
            .bg(theme::panel())
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .child(
                div()
                    .text_size(px(22. * now.subtitle_size as f32 / 100.))
                    .line_height(relative(1.2))
                    .child("Subtitles look like this"),
            );
        let s = &self.session;
        let page = v_flex()
            .w_full()
            .max_w(px(720.))
            .px_6()
            .pb_8()
            .child(ui::title("Settings"))
            .child(part("Playback"))
            .child(line(
                "Quality".into(),
                "Lower helps on a slow connection. Your server makes the smaller copy.".into(),
                quality.into_any_element(),
            ))
            .child(switch(
                "play-next",
                "Play the next episode",
                "When one ends, the next starts by itself.",
                now.play_next,
                |s, on| s.play_next = on,
                cx,
            ))
            .child(line(
                "Esc while a film plays".into(),
                ESCAPES.iter().find(|e| e.0 == now.escape).unwrap().2.into(),
                self.what_escape_does(now.escape, cx),
            ))
            .child(switch(
                "skip-intros",
                "Skip intros",
                "Without asking, where your server knows the times.",
                now.skip_intros,
                |s, on| s.skip_intros = on,
                cx,
            ))
            .child(switch(
                "skip-recaps",
                "Skip recaps",
                "The \"previously on\" part, where your server knows the times.",
                now.skip_recaps,
                |s, on| s.skip_recaps = on,
                cx,
            ))
            .child(part("Audio"))
            .child(line(
                "Languages".into(),
                audio_words.into(),
                self.add_language(true, spoken, cx),
            ))
            .children(self.languages(true, spoken, cx))
            .child(part("Subtitles"))
            .child(line(
                "Show them".into(),
                show_words.into(),
                self.when_subtitles(show, cx),
            ))
            .child(line(
                "Languages".into(),
                read_words.into(),
                self.add_language(false, spoken, cx),
            ))
            .children(self.languages(false, spoken, cx))
            .child(line(
                "Size".into(),
                "For everything you watch on this computer.".into(),
                size.into_any_element(),
            ))
            .child(sample)
            .child(switch(
                "subtitles-low",
                "Always at the bottom",
                "Some files put lines in the middle or at the top, in their own colours. Off: as the file wants.",
                now.subtitles_low,
                |s, on| s.subtitles_low = on,
                cx,
            ))
            .child(part("Account"))
            .child(line(
                s.user.name.clone().into(),
                format!(
                    "{}, Jellyfin {}, {}",
                    s.server.name, s.server.version, s.server.url
                )
                .into(),
                ui::quiet("sign-out", cx)
                    .icon(ui::icon("log-out"))
                    .label("Sign out")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Account::SignOut)))
                    .into_any_element(),
            ))
            .children(self.others.iter().enumerate().map(|(i, o)| {
                let (to, who) = (o.clone(), o.clone());
                line(
                    o.user.name.clone().into(),
                    format!("{}, {}", o.server.name, o.server.url).into(),
                    h_flex()
                        .gap_2()
                        .child(ui::quiet(("switch-to", i), cx).label("Switch").on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(Account::Switch(to.clone()))),
                        ))
                        .child(
                            ui::quiet(("leave", i), cx)
                                .icon(ui::icon("log-out"))
                                .label("Sign out")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(Account::Leave(who.clone()))
                                })),
                        )
                        .into_any_element(),
                )
            }))
            .child(line(
                "Another server or person".into(),
                "Everybody stays signed in. Switch at the top of the window.".into(),
                ui::quiet("add", cx)
                    .icon(ui::icon("plus"))
                    .label("Add")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Account::Add)))
                    .into_any_element(),
            ))
            .child(
                div()
                    .text_color(theme::text_2())
                    .child("Only the sign-ins and these settings are kept on this computer."),
            )
            .child(part("About"))
            .child(self.about(cx))
            .child(switch(
                "check-updates",
                "Look for updates when Kinocta starts",
                "Asks GitHub for the newest version. Nothing about you is sent.",
                now.check_updates,
                |s, on| s.check_updates = on,
                cx,
            ))
            .child(part("Help with problems"))
            .child(switch(
                "console",
                "Debug console",
                "Press F12 on any page to open or close it. It shows what your server gives and what goes wrong. Nothing is saved or sent.",
                now.console,
                |s, on| s.console = on,
                cx,
            ));
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .id("settings")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scrolls[3])
                    .pt_6()
                    .child(page),
            )
            .vertical_scrollbar(&self.scrolls[3])
    }

    /// The logo, the version, and if there is a newer one.
    fn about(&self, cx: &mut Context<Self>) -> Div {
        let more = match &self.update {
            Update::Unknown => format!("Version {VERSION}"),
            Update::Busy => format!("Version {VERSION}. Looking for a newer one"),
            Update::Newest => format!("Version {VERSION}. This is the newest"),
            Update::Ready(v) => format!("Version {VERSION}. Version {v} is ready to download"),
            Update::Failed => format!("Version {VERSION}. GitHub did not answer, try again later"),
        };
        let button = match &self.update {
            Update::Ready(_) => ui::primary("download", cx)
                .icon(ui::icon("download"))
                .label("Open the download page")
                .on_click(|_, _, cx| cx.open_url(&format!("{HOME}/releases/latest"))),
            u => ui::quiet("look", cx)
                .icon(ui::icon("refresh-cw"))
                .label("Check for updates")
                .loading(*u == Update::Busy)
                .on_click(cx.listener(|this, _, _, cx| this.look_for_update(cx))),
        };
        h_flex()
            .py_4()
            .gap_4()
            .border_t_1()
            .border_color(theme::glass())
            .child(ui::drawing(
                include_str!("../assets/icon/icon.svg"),
                56.,
                56.,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(ts::SECTION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(APP_NAME),
                    )
                    .child(div().mt_1().text_color(theme::text_2()).child(more))
                    .child(
                        div()
                            .text_color(theme::text_2())
                            .child("Free and open source, GPL-3.0"),
                    ),
            )
            .child(
                v_flex().gap_2().flex_shrink_0().child(button).child(
                    ui::quiet("source", cx)
                        .icon(ui::icon("external-link"))
                        .label("Source code")
                        .on_click(|_, _, cx| cx.open_url(HOME)),
                ),
            )
    }

    fn look_for_update(&mut self, cx: &mut Context<Self>) {
        if self.update == Update::Busy {
            return;
        }
        self.update = Update::Busy;
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async { newest_version() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.update = match r {
                    Ok(v) if newer(&v, VERSION) => Update::Ready(v),
                    Ok(_) => Update::Newest,
                    Err(_) => Update::Failed,
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Detail {
    /// The episodes of the chosen season.
    fn shown(&self) -> Arc<Vec<Item>> {
        let Some(l) = self.episodes.ready() else {
            return Arc::default();
        };
        Arc::new(
            l.iter()
                .filter(|e| e.season == self.season)
                .cloned()
                .collect(),
        )
    }

    /// The chosen season itself. Its number says more than its id: a show in
    /// several folders can have the same season twice.
    fn this_season(&self) -> Option<Item> {
        let l = self.episodes.ready()?;
        let id = l
            .iter()
            .find(|e| e.season == self.season)?
            .season_id
            .clone();
        let by_id = self.seasons.iter().find(|s| Some(&s.id) == id.as_ref());
        by_id
            .or_else(|| {
                let n = self.season?;
                self.seasons.iter().find(|s| s.number == Some(n))
            })
            .cloned()
    }

    /// The film itself, or the episode the server says is next. When all is
    /// watched: the first one again.
    fn to_play(&self) -> Option<Item> {
        if self.item.kind != Kind::Series {
            return Some(self.item.clone());
        }
        let l = self.episodes.ready();
        let id = self.next.as_ref().map(|n| &n.id);
        l.and_then(|l| {
            l.iter()
                .find(|e| Some(&e.id) == id)
                .or_else(|| l.iter().find(|e| !e.user_data.played))
                .or(l.first())
                .cloned()
        })
        .or_else(|| self.next.clone())
    }

    /// Where the chosen season stands in the row of seasons.
    fn chip(&self) -> usize {
        let mut all: Vec<_> = self
            .episodes
            .ready()
            .map_or(vec![], |l| l.iter().map(|e| e.season).collect());
        all.dedup();
        all.iter().position(|s| *s == self.season).unwrap_or(0)
    }

    fn show_chip(&self) {
        self.strip.scroll_to_item(self.chip());
    }

    /// Opens the season, and the place in it, that the person is at.
    fn settle(&mut self) {
        let Some(l) = self.episodes.ready().cloned() else {
            return;
        };
        let next = self.to_play();
        if self.season.is_none() || !l.iter().any(|e| e.season == self.season) {
            self.season = next.as_ref().or(l.first()).and_then(|n| n.season);
        }
        if self.find_place {
            self.find_place = false;
            self.show_chip();
            let place = next.and_then(|n| self.shown().iter().position(|e| e.id == n.id));
            self.list
                .scroll_to_item(place.unwrap_or(0), ScrollStrategy::Top);
        }
    }
}

/// "512": the number people count by, whatever the seasons do. "s2 e4" or
/// "2x4": season and episode.
fn find_episode(l: &[Item], words: &str) -> Option<Item> {
    let parts: Vec<i64> = words
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    match parts[..] {
        [season, n] => l
            .iter()
            .find(|e| e.season == Some(season) && e.number == Some(n)),
        [n] => {
            let mut plain = l.iter().filter(|e| e.season != Some(0));
            // Some shows start again at 1 in every season, some do not.
            let again = plain
                .clone()
                .any(|e| e.season > Some(1) && e.number == Some(1));
            match again {
                true => plain.nth(usize::try_from(n - 1).ok()?),
                false => plain.find(|e| e.number == Some(n)),
            }
        }
        _ => None,
    }
    .cloned()
}

fn section(words: &'static str) -> Div {
    div()
        .px_6()
        .pt_4()
        .pb_3()
        .flex_shrink_0()
        .text_size(px(ts::SECTION))
        .line_height(px(24.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(words)
}

/// A small button that opens a menu.
fn tool(id: &'static str, icon: &str, words: String, cx: &App) -> Button {
    ui::quiet(id, cx)
        .h(px(36.))
        .px(px(14.))
        .icon(ui::icon(icon).size(px(16.)))
        .label(words)
}

/// How wide the poster of a show is: all the height its text leaves free.
/// The text counts as four lines always, so nothing jumps when it arrives.
fn show_poster(tall: f32, column: f32) -> f32 {
    const BARS: f32 = 88.;
    const TEXT: f32 = 456.;
    ((tall - BARS - TEXT) / 1.5).clamp(180., 340.).min(column)
}

fn ghost(shape: Shape) -> Div {
    let (w, h) = if shape == Shape::Poster {
        POSTER
    } else {
        STILL
    };
    div()
        .w(px(w))
        .h(px(h + 48.))
        .flex_shrink_0()
        .child(div().w_full().h(px(h)).rounded(px(8.)).bg(theme::glass()))
}

fn left(i: &Item) -> String {
    format!("{} left", ui::length(i.seconds() - i.position()))
}

fn facts(i: &Item) -> String {
    let mut l = vec![];
    l.extend(i.year.map(|y| y.to_string()));
    if i.kind == Kind::Movie && i.seconds() > 0. {
        l.push(ui::length(i.seconds()));
    }
    l.extend(i.official_rating.clone());
    l.extend(i.community_rating.map(|r| format!("{r:.1} of 10")));
    l.extend(i.genres.iter().take(3).cloned());
    l.join("  ·  ")
}

/// Some descriptions carry bits of web page.
fn plain(s: &str) -> String {
    let s = s
        .replace("<br>", "\n")
        .replace("<br />", "\n")
        .replace("<br/>", "\n");
    let mut out = String::with_capacity(s.len());
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out.trim().to_owned()
}

impl Render for Browse {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((p, _)) = self.player.as_ref().filter(|p| p.0.read(cx).full()) {
            return div().size_full().child(p.clone());
        }
        let bar = self.with_bar(cx).then(|| {
            let p = self.player.as_ref().unwrap().0.clone();
            p.update(cx, |p, cx| p.bar(window, cx))
        });
        self.glide(window);
        if self.goto_turn != self.turn {
            self.goto_turn = self.turn;
            self.goto_error = None;
            self.goto.update(cx, |g, cx| g.set_value("", window, cx));
        }
        for (n, list) in [&self.films, &self.shows].into_iter().enumerate() {
            if let (Load::Ready(l), None) = (list, &self.sifted[n]) {
                self.sifted[n] = Some(Arc::new(self.sifts[n].apply(l)));
            }
        }
        let backdrop = self.backdrop(cx);
        let page = match self.page.clone() {
            Page::Home => div()
                .size_full()
                .child(self.home(window, cx))
                .vertical_scrollbar(&self.scrolls[0])
                .into_any_element(),
            Page::Films => self.grid("films-grid", &self.films, 0, window, cx),
            Page::Shows => self.grid("shows-grid", &self.shows, 1, window, cx),
            Page::Watchlist => self.watchlist(cx),
            Page::Search => match &self.found {
                Some(l) => self.results(l, cx),
                None => div()
                    .p_6()
                    .text_color(theme::text_2())
                    .child("Type a film, show or episode name.")
                    .into_any_element(),
            },
            Page::Item(id) => self.detail(&id, window, cx).into_any_element(),
            Page::Settings => self.settings(cx).into_any_element(),
            Page::Collections => self.collections(window, cx),
            Page::Shelf(id) => self.shelf(&id, cx),
        };
        let page = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .overflow_hidden()
            .children(backdrop)
            .child(
                v_flex()
                    .size_full()
                    .relative()
                    .child(self.head(cx))
                    .when_some(self.note.clone(), |d, n| {
                        d.child(ui::line("triangle-alert", theme::bad(), n).px_6().pb_2())
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .relative()
                            .child(page)
                            .with_animation(
                                ("page", self.turn),
                                motion::arrive(motion::PAGE),
                                |d, t| d.opacity(t).top(px(12. * (1. - t))),
                            ),
                    ),
            );
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(page)
            .children(bar)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{find_episode, Item, Order, Sift};

    fn film(name: &str, year: i64, played: bool, genre: &str) -> Item {
        let i = json!({"Name": name, "ProductionYear": year, "Genres": [genre],
            "UserData": {"Played": played}});
        serde_json::from_value(i).unwrap()
    }

    #[test]
    fn sorts_and_filters() {
        let l = [
            film("A", 1999, true, "Drama"),
            film("B", 2020, false, "Action"),
            film("C", 2005, false, "Drama"),
        ];
        let names = |s: Sift| {
            let l = s.apply(&l);
            l.into_iter().map(|i| i.name).collect::<String>()
        };
        assert_eq!(names(Sift::default()), "ABC");
        let year = Order::Year;
        assert_eq!(
            names(Sift {
                order: year,
                ..Default::default()
            }),
            "BCA"
        );
        let drama = Sift {
            genre: Some("Drama".into()),
            unwatched: true,
            ..Default::default()
        };
        assert_eq!(names(drama), "C");
    }

    #[test]
    fn finds_an_episode_by_what_people_type() {
        let e = |season: i64, number: i64| -> Item {
            let i = json!({"ParentIndexNumber": season, "IndexNumber": number});
            serde_json::from_value(i).unwrap()
        };
        let again = [e(1, 1), e(1, 2), e(2, 1), e(2, 2), e(0, 1)];
        let on = [e(1, 1), e(1, 2), e(2, 3), e(2, 4), e(0, 1)];
        let find = |l: &[Item], w: &str| find_episode(l, w).map(|e| e.code());
        assert_eq!(find(&again, "3").as_deref(), Some("S2 E1"));
        assert_eq!(find(&on, "3").as_deref(), Some("S2 E3"));
        assert_eq!(find(&again, "s2 e2").as_deref(), Some("S2 E2"));
        assert_eq!(find(&again, "2x2").as_deref(), Some("S2 E2"));
        for wrong in ["0", "99", "abc", "1 2 3"] {
            assert_eq!(find(&again, wrong), None, "{wrong}");
        }
    }
}
