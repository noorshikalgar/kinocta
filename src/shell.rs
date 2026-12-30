//! The window frame: title bar on top, one screen below it.

use std::net::SocketAddr;

use gpui_kit::component::{h_flex, v_flex, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::api::{Client, Error};
use crate::browse::{Account, Browse};
use crate::connect::{Connect, Pick, SignedIn};
use crate::console::{self, Console};
use crate::player::BAR;
use crate::session::{Session, Store};
use crate::settings;
use crate::theme::{self, size as ts};
use crate::ui;

enum Screen {
    Connect {
        view: Entity<Connect>,
        _done: [Subscription; 2],
    },
    Home(Box<Home>),
}

struct Home {
    session: Session,
    client: Client,
    kept: bool,
    link: Link,
    view: Entity<Browse>,
    _out: Subscription,
}

#[derive(Clone, Copy, PartialEq)]
enum Link {
    Checking,
    Good,
    Bad(Error),
}

pub struct Shell {
    store: Store,
    ask: Option<SocketAddr>,
    screen: Screen,
    work: Task<()>,
    console: Entity<Console>,
    _keys: Subscription,
}

impl Shell {
    /// `ask`: where to search for servers, `None` to not search.
    pub fn new(
        store: Store,
        ask: Option<SocketAddr>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        settings::load(&store, cx);
        let console = cx.new(|_| Console::new());
        console::share(&console, cx);
        let mut this = Self {
            screen: connect_screen(&store, ask, window, cx),
            store,
            ask,
            work: Task::ready(()),
            console,
            _keys: cx.observe_keystrokes(|this, e, _, cx| {
                let k = &e.keystroke;
                if k.key == console::KEY && !k.modifiers.modified() {
                    let server = match &this.screen {
                        Screen::Home(h) => Some(h.session.server.version.clone()),
                        _ => None,
                    };
                    this.console.update(cx, |c, cx| c.toggle(server, cx));
                }
            }),
        };
        if let Some((session, client)) = this.store.load() {
            this.enter(session, client, window, cx);
        }
        this
    }

    /// The home of somebody who was signed in before.
    fn enter(
        &mut self,
        session: Session,
        client: Client,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let others = self.store.others();
        self.screen = home_screen(session, client, true, Link::Checking, others, window, cx);
        self.check(window, cx);
    }

    fn switch(&mut self, to: &Session, window: &mut Window, cx: &mut Context<Self>) {
        self.work = Task::ready(());
        match self.store.switch(to) {
            Some((session, client)) => self.enter(session, client, window, cx),
            None => {
                self.store.leave(to);
                self.screen = connect_screen(&self.store, self.ask, window, cx);
                if let Screen::Connect { view, .. } = &self.screen {
                    let words = "This computer has lost the sign-in.";
                    view.update(cx, |v, cx| v.sign_in_again(to.server.clone(), words, cx));
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn account(&mut self, what: &Account, window: &mut Window, cx: &mut Context<Self>) {
        if let (Screen::Home(h), false) = (&self.screen, matches!(what, Account::Leave(_))) {
            // A small player is still on: the server hears where it stopped.
            h.view.update(cx, |v, cx| v.stop(window, cx));
        }
        match what {
            Account::SignOut => self.sign_out(window, cx),
            Account::Switch(to) => self.switch(to, window, cx),
            // Nobody is signed out: the list on that page leads back.
            Account::Add => {
                self.work = Task::ready(());
                self.screen = connect_screen(&self.store, self.ask, window, cx);
                cx.notify();
            }
            Account::Leave(who) => {
                if let Some(client) = self.store.leave(who) {
                    cx.background_executor()
                        .spawn(async move { client.sign_out() })
                        .detach();
                }
                if let Screen::Home(h) = &self.screen {
                    let others = self.store.others();
                    h.view.update(cx, |v, cx| v.set_others(others, cx));
                }
            }
        }
    }

    /// The page is already on screen; this only finds out if the server
    /// still knows us.
    fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Home(home) = &mut self.screen else {
            return;
        };
        home.link = Link::Checking;
        cx.notify();
        let client = home.client.clone();
        self.work = cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { client.me() })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Screen::Home(home) = &mut this.screen else {
                    return;
                };
                match r {
                    Err(Error::Denied) => {
                        let server = home.session.server.clone();
                        this.store.forget();
                        this.screen = connect_screen(&this.store, this.ask, window, cx);
                        if let Screen::Connect { view, .. } = &this.screen {
                            view.update(cx, |v, cx| {
                                v.sign_in_again(
                                    server,
                                    "The server has signed this computer out.",
                                    cx,
                                )
                            });
                        }
                    }
                    Err(e) => home.link = Link::Bad(e),
                    Ok(_) => home.link = Link::Good,
                }
                cx.notify();
            });
        });
    }

    pub(crate) fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Screen::Home(home) = &self.screen {
            let client = home.client.clone();
            // Gone from this computer at once; the server hears it when it can.
            self.store.forget();
            cx.background_executor()
                .spawn(async move { client.sign_out() })
                .detach();
        }
        self.work = Task::ready(());
        self.screen = connect_screen(&self.store, self.ask, window, cx);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn browse(&self) -> Entity<Browse> {
        match &self.screen {
            Screen::Home(h) => h.view.clone(),
            _ => panic!("not signed in"),
        }
    }

    #[cfg(test)]
    pub(crate) fn console(&self, cx: &App) -> String {
        self.console.read(cx).describe()
    }

    #[cfg(test)]
    pub(crate) fn connect(&self) -> Entity<Connect> {
        match &self.screen {
            Screen::Connect { view, .. } => view.clone(),
            _ => panic!("signed in"),
        }
    }

    /// The screen in words, for the journey tests.
    #[cfg(test)]
    pub(crate) fn describe(&self, cx: &App) -> String {
        match &self.screen {
            Screen::Connect { view, .. } => view.read(cx).describe(),
            Screen::Home(h) => format!(
                "home of {} on {}, {}",
                h.session.user.name,
                h.session.server.name,
                match h.link {
                    Link::Checking => "checking",
                    Link::Good => "connected",
                    Link::Bad(_) => "in trouble",
                }
            ),
        }
    }

    /// Trouble with the server or the sign-in, one line above the page.
    fn strip(&self, home: &Home, cx: &mut Context<Self>) -> Option<Div> {
        let name = &home.session.server.name;
        let words = match home.link {
            Link::Bad(Error::NoAnswer) => {
                format!("{name} is not answering. You are still signed in.")
            }
            Link::Bad(e) => crate::connect::explain(e, name),
            _ if !home.kept => {
                "This computer could not save the sign-in. You will need a new code the next time."
                    .into()
            }
            _ => return None,
        };
        Some(
            h_flex()
                .px_6()
                .py_2()
                .gap_4()
                .flex_shrink_0()
                .bg(theme::canvas_top())
                .child(ui::line("wifi-off", theme::bad(), words).flex_1())
                .when(matches!(home.link, Link::Bad(_)), |d| {
                    d.child(
                        ui::quiet("retry", cx)
                            .h(px(36.))
                            .label("Try again")
                            .on_click(cx.listener(|this, _, w, cx| {
                                if let Screen::Home(h) = &this.screen {
                                    h.view.update(cx, |v, cx| v.load_home(cx));
                                }
                                this.check(w, cx)
                            })),
                    )
                }),
        )
    }
}

fn home_screen(
    session: Session,
    client: Client,
    kept: bool,
    link: Link,
    others: Vec<Session>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Screen {
    let view = cx.new(|cx| Browse::new(session.clone(), client.clone(), window, cx));
    view.update(cx, |v, cx| v.set_others(others, cx));
    let out = cx.subscribe_in(&view, window, |this, _, e: &Account, w, cx| {
        this.account(e, w, cx)
    });
    Screen::Home(Box::new(Home {
        session,
        client,
        kept,
        link,
        view,
        _out: out,
    }))
}

fn connect_screen(
    store: &Store,
    ask: Option<SocketAddr>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Screen {
    let view = cx.new(|cx| Connect::new(store.clone(), ask, window, cx));
    let signed_in = cx.subscribe_in(&view, window, |this, _, e: &SignedIn, window, cx| {
        let (s, c) = (e.session.clone(), e.client.clone());
        let others = this.store.others();
        this.screen = home_screen(s, c, e.kept, Link::Good, others, window, cx);
        cx.notify();
    });
    let picked = cx.subscribe_in(&view, window, |this, _, e: &Pick, window, cx| {
        this.switch(&e.0, window, cx)
    });
    Screen::Connect {
        view,
        _done: [signed_in, picked],
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (screen, strip, bare, bar) = match &self.screen {
            Screen::Connect { view, .. } => (view.clone().into_any_element(), None, false, 0.),
            Screen::Home(home) => (
                home.view.clone().into_any_element(),
                self.strip(home, cx),
                home.view.read(cx).immersive(cx),
                if home.view.read(cx).with_bar(cx) {
                    BAR
                } else {
                    0.
                },
            ),
        };
        v_flex()
            .size_full()
            .relative()
            // The player leaves the window open for the video under it.
            .when(!bare, |d| {
                // Not under the bar: it has the video.
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom(px(bar))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(theme::canvas_top(), 0.),
                            linear_color_stop(theme::canvas(), 0.6),
                        )),
                )
            })
            .text_color(theme::text())
            .text_size(px(ts::BODY))
            .line_height(px(20.))
            .when(!bare, |d| d.child(TitleBar::new().child(crate::APP_NAME)))
            .children(strip.filter(|_| !bare))
            .child(div().flex_1().min_h_0().w_full().child(screen))
            // The player puts it among its own things.
            .when(!bare, |d| {
                let c = self.console.clone();
                d.child(console::place(c, 16. + bar, window.viewport_size()))
            })
    }
}
