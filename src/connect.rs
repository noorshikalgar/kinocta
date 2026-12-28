//! Finding a server and signing in with Quick Connect.

use std::net::SocketAddr;
use std::time::Duration;

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{h_flex, v_flex, Disableable, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::api::{self, Client, Error, QuickConnect, Server};
use crate::discover::{self, Found};
use crate::motion;
use crate::session::{Session, Store};
use crate::theme::{self, size as ts};
use crate::ui;

/// How often to ask whether the code was typed.
pub const ASK_EVERY: Duration = Duration::from_secs(2);

pub struct SignedIn {
    pub session: Session,
    pub client: Client,
    /// False when this computer could not store the sign-in.
    pub kept: bool,
}

/// Somebody who is signed in here already was chosen.
pub struct Pick(pub Session);

enum Step {
    Address,
    Code(Code),
    Typed(Typed),
}

struct Code {
    server: Server,
    state: CodeState,
    /// The first code ran out and this is another one.
    renewed: bool,
    copied: bool,
}

/// Signing in with a name and password.
struct Typed {
    server: Server,
    sending: bool,
    error: Option<SharedString>,
}

enum CodeState {
    Asking,
    Waiting { q: QuickConnect, lost: bool },
    Failed(Error),
    Off,
}

pub struct Connect {
    store: Store,
    ask: Option<SocketAddr>,
    /// Signed in on this computer already.
    people: Vec<Session>,
    device: String,
    step: Step,
    address: Entity<InputState>,
    name: Entity<InputState>,
    password: Entity<InputState>,
    /// `None` while the search runs.
    found: Option<Vec<Found>>,
    connecting: bool,
    error: Option<SharedString>,
    /// The text the error is about.
    tried: SharedString,
    /// Why we are here again, for example after being signed out.
    note: Option<SharedString>,
    // Dropping a task stops it, so replacing one cancels the old work.
    search: Task<()>,
    work: Task<()>,
    _typing: [Subscription; 3],
}

impl EventEmitter<SignedIn> for Connect {}
impl EventEmitter<Pick> for Connect {}

impl Connect {
    pub fn new(
        store: Store,
        ask: Option<SocketAddr>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address = cx
            .new(|cx| InputState::new(window, cx).placeholder("192.168.1.20 or films.example.net"));
        let typing = cx.subscribe_in(&address, window, |this, _, e: &InputEvent, window, cx| {
            match e {
                InputEvent::PressEnter { .. } => this.connect_typed(window, cx),
                // Enter also reports a change, with the same text.
                InputEvent::Change
                    if this.error.is_some() && this.address.read(cx).value() != this.tried =>
                {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            }
        });
        address.update(cx, |a, cx| a.focus(window, cx));
        let name = cx.new(|cx| InputState::new(window, cx));
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let next = cx.subscribe_in(&name, window, |this, _, e: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = e {
                this.password.update(cx, |p, cx| p.focus(window, cx));
            }
        });
        let send = cx.subscribe_in(&password, window, |this, _, e: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = e {
                this.send_password(window, cx);
            }
        });
        let people = store.people();
        let last = store.last_server().filter(|_| people.is_empty());
        let mut this = Self {
            people,
            device: store.next_device(),
            store,
            ask,
            step: Step::Address,
            address,
            name,
            password,
            found: None,
            connecting: false,
            error: None,
            tried: SharedString::default(),
            note: None,
            search: Task::ready(()),
            work: Task::ready(()),
            _typing: [typing, next, send],
        };
        match last {
            Some(server) => this.ask_code(server, false, cx),
            None => this.look_around(cx),
        }
        this
    }

    /// Straight to the code: the server is known, the sign-in was lost.
    pub fn sign_in_again(&mut self, server: Server, note: &str, cx: &mut Context<Self>) {
        self.note = Some(note.to_owned().into());
        self.ask_code(server, false, cx);
    }

    fn look_around(&mut self, cx: &mut Context<Self>) {
        self.found = None;
        cx.notify();
        let Some(ask) = self.ask else {
            self.found = Some(vec![]);
            return;
        };
        self.search = cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { discover::search(ask) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.found = Some(found);
                cx.notify();
            });
        });
    }

    fn connect_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tried = self.address.read(cx).value();
        let typed = self.tried.to_string();
        if api::candidates(&typed).is_empty() {
            self.error = Some(match typed.trim().is_empty() {
                true => "Type the address of your server first.".into(),
                false => "This does not look like an address. Try something like 192.168.1.20 or films.example.net.".into(),
            });
            self.address.update(cx, |a, cx| a.focus(window, cx));
            return cx.notify();
        }
        self.connect(typed, cx);
    }

    fn connect(&mut self, address: String, cx: &mut Context<Self>) {
        if self.connecting {
            return;
        }
        self.connecting = true;
        self.error = None;
        cx.notify();
        self.work = cx.spawn(async move |this, cx| {
            let asked = address.clone();
            let r = cx
                .background_executor()
                .spawn(async move { api::find(&asked) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.connecting = false;
                match r {
                    Ok(server) => this.ask_code(server, false, cx),
                    Err(e) => this.error = Some(explain(e, address.trim()).into()),
                }
                cx.notify();
            });
        });
    }

    fn ask_code(&mut self, server: Server, renewed: bool, cx: &mut Context<Self>) {
        let client = Client::new(&server.url, &self.device(), None);
        self.step = Step::Code(Code {
            server,
            state: CodeState::Asking,
            renewed,
            copied: false,
        });
        cx.notify();
        self.work = cx.spawn(async move |this, cx| {
            let c = client.clone();
            let r = cx
                .background_executor()
                .spawn(async move {
                    match c.quick_connect_enabled()? {
                        true => c.quick_connect_start().map(Some),
                        false => Ok(None),
                    }
                })
                .await;
            let q = match r {
                Ok(Some(q)) => q,
                Ok(None) | Err(Error::Denied) => return set(&this, cx, CodeState::Off),
                Err(e) => return set(&this, cx, CodeState::Failed(e)),
            };
            set(
                &this,
                cx,
                CodeState::Waiting {
                    q: q.clone(),
                    lost: false,
                },
            );
            loop {
                cx.background_executor().timer(ASK_EVERY).await;
                let (c, secret) = (client.clone(), q.secret.clone());
                let r = cx
                    .background_executor()
                    .spawn(async move {
                        match c.quick_connect_check(&secret)? {
                            true => c.quick_connect_finish(&secret).map(Some),
                            false => Ok(None),
                        }
                    })
                    .await;
                let keep_asking = this.update(cx, |this, cx| this.heard(r, cx));
                if !matches!(keep_asking, Ok(true)) {
                    return;
                }
            }
        });
    }

    /// What the server said about the code. True: ask again later.
    fn heard(
        &mut self,
        r: api::Result<Option<(String, api::User)>>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Step::Code(code) = &mut self.step else {
            return false;
        };
        match r {
            Ok(Some((token, user))) => {
                let server = code.server.clone();
                self.signed_in(server, token, user, cx);
                false
            }
            // The code ran out: get a new one without being asked.
            Err(Error::Gone) => {
                let server = code.server.clone();
                self.ask_code(server, true, cx);
                false
            }
            Err(Error::Denied) => {
                code.state = CodeState::Off;
                cx.notify();
                false
            }
            other => {
                if let CodeState::Waiting { lost, .. } = &mut code.state {
                    if *lost != other.is_err() {
                        *lost = other.is_err();
                        cx.notify();
                    }
                }
                true
            }
        }
    }

    fn device(&self) -> String {
        match self.device.is_empty() {
            true => self.store.device_id(),
            false => self.device.clone(),
        }
    }

    fn signed_in(
        &mut self,
        server: Server,
        token: String,
        user: api::User,
        cx: &mut Context<Self>,
    ) {
        let session = Session {
            server,
            user,
            device: self.device.clone(),
        };
        // The same person again: the new sign-in takes the place of the old.
        let old = self.store.client(&session);
        let kept = self.store.save(&session, &token);
        if let Some(old) = old.filter(|_| kept) {
            cx.background_executor()
                .spawn(async move { old.sign_out() })
                .detach();
        }
        let client = Client::new(&session.server.url, &self.device(), Some(token));
        cx.emit(SignedIn {
            session,
            client,
            kept,
        });
    }

    fn type_password(&mut self, server: Server, window: &mut Window, cx: &mut Context<Self>) {
        self.work = Task::ready(());
        self.step = Step::Typed(Typed {
            server,
            sending: false,
            error: None,
        });
        self.password
            .update(cx, |p, cx| p.set_value("", window, cx));
        self.name.update(cx, |n, cx| n.focus(window, cx));
        cx.notify();
    }

    fn send_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        let password = self.password.read(cx).value().to_string();
        let device = self.device();
        let Step::Typed(t) = &mut self.step else {
            return;
        };
        if t.sending {
            return;
        }
        cx.notify();
        if name.is_empty() {
            t.error = Some("Type your name first.".into());
            return self.name.update(cx, |n, cx| n.focus(window, cx));
        }
        (t.sending, t.error) = (true, None);
        let client = Client::new(&t.server.url, &device, None);
        self.work = cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { client.sign_in(&name, &password) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Step::Typed(t) = &mut this.step else {
                    return;
                };
                t.sending = false;
                match r {
                    Ok((token, user)) => {
                        let server = t.server.clone();
                        // Nothing keeps the password longer than needed.
                        this.password
                            .update(cx, |p, cx| p.set_value("", window, cx));
                        this.signed_in(server, token, user, cx);
                    }
                    Err(e) => {
                        t.error = Some(match e {
                            Error::Denied => {
                                "The name or the password is wrong, or this account may not sign in."
                                    .into()
                            }
                            e => explain(e, &t.server.name).into(),
                        });
                        this.password.update(cx, |p, cx| {
                            // Hidden text cannot be corrected, only typed again.
                            if e == Error::Denied {
                                p.set_value("", window, cx);
                            }
                            p.focus(window, cx)
                        });
                    }
                }
                cx.notify();
            });
        });
    }

    fn other_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.work = Task::ready(());
        self.step = Step::Address;
        self.note = None;
        self.error = None;
        self.address.update(cx, |a, cx| a.focus(window, cx));
        self.look_around(cx);
    }

    #[cfg(test)]
    pub(crate) fn test_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Step::Code(c) = &self.step {
            let server = c.server.clone();
            self.type_password(server, window, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn describe(&self) -> String {
        match &self.step {
            Step::Typed(t) => format!(
                "password for {}: {}",
                t.server.name,
                t.error.clone().unwrap_or_default()
            ),
            Step::Address if !self.people.is_empty() && self.error.is_none() => {
                format!("{} signed in, address", self.people.len())
            }
            Step::Address => match &self.error {
                Some(e) => format!("address: {e}"),
                None => "address".into(),
            },
            Step::Code(c) => match &c.state {
                CodeState::Asking => "asking for a code".into(),
                CodeState::Waiting { q, lost } => format!(
                    "{}code {} for {}{}",
                    if c.renewed { "new " } else { "" },
                    q.code,
                    c.server.name,
                    if *lost { ", not answering" } else { "" }
                ),
                CodeState::Failed(e) => format!("failed: {e:?}"),
                CodeState::Off => format!("quick connect is off on {}", c.server.name),
            },
        }
    }

    fn address_step(&self, cx: &mut Context<Self>) -> Div {
        let row = || h_flex().w_full().h(px(64.)).px_4().gap_3().rounded(px(12.));
        let around = v_flex().w_full().gap_2().map(|d| match &self.found {
            None => d.child(
                row()
                    .bg(theme::glass())
                    .child(Spinner::new().with_size(px(20.)))
                    .child(
                        div()
                            .text_color(theme::text_2())
                            .child("Looking for servers on your network"),
                    ),
            ),
            Some(f) if f.is_empty() => d.child(
                row()
                    .bg(theme::glass())
                    .child(ui::icon("server-off").size(px(20.)))
                    .child(
                        div()
                            .flex_1()
                            .text_color(theme::text_2())
                            .child("No server found on your network"),
                    )
                    .child(
                        ui::quiet("again", cx)
                            .h(px(36.))
                            .px(px(14.))
                            .label("Look again")
                            .on_click(cx.listener(|this, _, _, cx| this.look_around(cx))),
                    ),
            ),
            Some(f) => d.children(f.iter().enumerate().map(|(i, f)| self.found_row(i, f, cx))),
        });
        v_flex()
            .w_full()
            .child(ui::title(match self.people.is_empty() {
                true => "Connect to your server",
                false => "Who is watching?",
            }))
            .when(!self.people.is_empty(), |d| {
                let rows = self.people.iter().enumerate();
                d.child(
                    div()
                        .mt_6()
                        .mb_2()
                        .text_color(theme::text_2())
                        .child("Signed in on this computer"),
                )
                .child(v_flex().w_full().gap_2().children(rows.map(|(i, s)| {
                    let to = s.clone();
                    self.row(
                        ("person", i),
                        "circle-user-round",
                        &s.user.name,
                        &s.server.name,
                        cx,
                    )
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Pick(to.clone()))))
                })))
            })
            .child(
                div()
                    .mt_6()
                    .mb_2()
                    .text_color(theme::text_2())
                    .child("On your network"),
            )
            .child(around)
            .child(
                div()
                    .mt_6()
                    .mb_2()
                    .text_color(theme::text_2())
                    .child("Or type its address"),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Styled::h(Input::new(&self.address), px(44.))
                                .aria_label("Address of your server")
                                .text_size(px(ts::BODY))
                                .disabled(self.connecting),
                        ),
                    )
                    .child(
                        ui::primary("connect", cx)
                            // Same width with and without the turning circle.
                            .w(px(128.))
                            .label("Connect")
                            .loading(self.connecting)
                            .on_click(cx.listener(|this, _, w, cx| this.connect_typed(w, cx))),
                    ),
            )
            // Always there, so nothing moves when a message comes.
            .child(
                div().mt_3().min_h(px(44.)).children(
                    self.error
                        .clone()
                        .map(|e| ui::line("triangle-alert", theme::bad(), e)),
                ),
            )
            .when(self.people.is_empty(), |d| {
                d.child(
                    h_flex()
                        .mt_2()
                        .gap_3()
                        .text_color(theme::text_2())
                        .child(div().flex_1().min_w_0().child(
                            "No server yet? Jellyfin is free and runs on your own computer.",
                        ))
                        .child(
                            ui::quiet("jellyfin", cx)
                                .h(px(36.))
                                .px(px(14.))
                                .flex_shrink_0()
                                .icon(ui::icon("external-link"))
                                .label("Get Jellyfin")
                                .on_click(|_, _, cx| cx.open_url("https://jellyfin.org/downloads")),
                        ),
                )
            })
    }

    fn found_row(&self, i: usize, f: &Found, cx: &mut Context<Self>) -> Button {
        let address = f.address.clone();
        self.row(("found", i), "server", &f.name, f.short(), cx)
            .on_click(cx.listener(move |this, _, _, cx| this.connect(address.clone(), cx)))
    }

    fn row(
        &self,
        id: (&'static str, usize),
        icon: &str,
        name: &str,
        more: &str,
        cx: &mut Context<Self>,
    ) -> Button {
        ui::quiet(id, cx)
            .w_full()
            .h(px(64.))
            .px_4()
            .rounded(px(12.))
            .disabled(self.connecting)
            .accessibility_label(format!("{name}, {more}"))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(ui::icon(icon).size(px(20.)))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .child(div().max_w_full().truncate().child(name.to_owned()))
                            .child(
                                div()
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(theme::text_2())
                                    .child(more.to_owned()),
                            ),
                    )
                    .child(ui::icon("chevron-right").size(px(20.))),
            )
    }

    fn typed_step(&self, t: &Typed, cx: &mut Context<Self>) -> Div {
        let label =
            |words: &'static str| div().mt_4().mb_2().text_color(theme::text_2()).child(words);
        let field = |state: &Entity<InputState>, words: &'static str| {
            Styled::h(Input::new(state), px(44.))
                .aria_label(words)
                .text_size(px(ts::BODY))
                .disabled(t.sending)
        };
        let server = t.server.clone();
        v_flex()
            .w_full()
            .child(ui::title(format!("Sign in to {}", t.server.name)))
            .child(label("Name"))
            .child(field(&self.name, "Name"))
            .child(label("Password"))
            .child(field(&self.password, "Password").mask_toggle())
            .child(
                div().mt_3().min_h(px(44.)).children(
                    t.error
                        .clone()
                        .map(|e| ui::line("triangle-alert", theme::bad(), e)),
                ),
            )
            .child(
                h_flex()
                    .mt_2()
                    .gap_2()
                    .child(
                        ui::primary("send", cx)
                            .w(px(128.))
                            .label("Sign in")
                            .loading(t.sending)
                            .on_click(cx.listener(|this, _, w, cx| this.send_password(w, cx))),
                    )
                    .child(ui::quiet("code", cx).label("Use a code instead").on_click(
                        cx.listener(move |this, _, _, cx| this.ask_code(server.clone(), false, cx)),
                    ))
                    .child(
                        ui::quiet("other", cx)
                            .label("Other server")
                            .on_click(cx.listener(|this, _, w, cx| this.other_server(w, cx))),
                    ),
            )
            .child(
                div()
                    .mt_4()
                    .text_size(px(ts::SMALL))
                    .text_color(theme::text_2())
                    .child("Your password goes to your server once and is not saved."),
            )
    }

    fn code_step(&self, code: &Code, cx: &mut Context<Self>) -> Div {
        let name = &code.server.name;
        let other = ui::quiet("other", cx)
            .label("Other server")
            .on_click(cx.listener(|this, _, w, cx| this.other_server(w, cx)));
        let server = code.server.clone();
        let retry = move |label: &'static str, cx: &mut Context<Self>| {
            ui::primary("retry", cx).label(label).on_click(
                cx.listener(move |this, _, _, cx| this.ask_code(server.clone(), false, cx)),
            )
        };
        let again = code.server.clone();
        let retry_quiet = ui::quiet("retry-code", cx)
            .label("Try the code again")
            .on_click(cx.listener(move |this, _, _, cx| this.ask_code(again.clone(), false, cx)));
        let head = v_flex()
            .w_full()
            .child(ui::title(format!("Sign in to {name}")))
            .children(
                self.note
                    .clone()
                    .map(|n| ui::line("info", theme::text_2(), n).mt_3()),
            );
        let server = code.server.clone();
        let typed = ui::quiet("typed", cx)
            .icon(ui::icon("key-round"))
            .label("Use name and password")
            .on_click(cx.listener(move |this, _, w, cx| this.type_password(server.clone(), w, cx)));
        let buttons = h_flex().mt_6().gap_2().flex_wrap();
        match &code.state {
            CodeState::Off => head
                .child(
                    ui::line("triangle-alert", theme::bad(), "Quick Connect is switched off on this server.")
                        .mt_6(),
                )
                .child(div().mt_3().text_color(theme::text_2()).child(
                    "The owner of the server can switch it on: Dashboard, General, Enable Quick Connect. Until then, use your name and password.",
                ))
                .child(buttons.child(typed).child(retry_quiet).child(other)),
            CodeState::Failed(e) => head
                .child(ui::line("triangle-alert", theme::bad(), explain(*e, name)).mt_6())
                .child(buttons.child(retry("Try again", cx)).child(other)),
            CodeState::Asking | CodeState::Waiting { .. } => {
                let (shown, plain, lost) = match &code.state {
                    CodeState::Waiting { q, lost } => (spaced(&q.code), Some(q.code.clone()), *lost),
                    _ => ("··· ···".to_owned(), None, false),
                };
                // Jellyfin's own page takes the code from the link.
                let page = format!(
                    "{}/web/#/quickconnect?code={}",
                    code.server.url,
                    plain.as_deref().unwrap_or("")
                );
                let plain_missing = plain.is_none();
                let state = match (lost, code.renewed) {
                    (true, _) => ui::line(
                        "wifi-off",
                        theme::bad(),
                        "The server is not answering. The app keeps trying.",
                    ),
                    (_, true) => ui::line(
                        "clock",
                        theme::text_2(),
                        "The last code ran out, this is a new one. Waiting for you to confirm it.",
                    ),
                    _ => ui::line(
                        "clock",
                        theme::text_2(),
                        "Waiting for you to confirm it. This page goes on by itself.",
                    ),
                };
                head.child(div().mt_6().text_color(theme::text_2()).child(
                    "Open Jellyfin in the browser, signed in as the person who will watch here, and confirm this code. On a phone: user menu, Quick Connect.",
                ))
                .child(
                    h_flex()
                        .mt_4()
                        .gap_4()
                        .child(
                            div()
                                .text_size(px(ts::CODE))
                                .line_height(px(56.))
                                .font_weight(FontWeight::BOLD)
                                .child(shown),
                        )
                        .child(
                            ui::quiet("copy", cx)
                                .h(px(36.))
                                .px(px(14.))
                                .w(px(112.))
                                .icon(ui::icon(if code.copied { "check" } else { "copy" }))
                                .label(if code.copied { "Copied" } else { "Copy" })
                                .disabled(plain.is_none())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let (Some(c), Step::Code(code)) = (&plain, &mut this.step) {
                                        cx.write_to_clipboard(ClipboardItem::new_string(c.clone()));
                                        code.copied = true;
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .child(state.mt_4().min_h(px(44.)))
                .child(
                    h_flex()
                        .mt_4()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            ui::primary("open", cx)
                                .icon(ui::icon("external-link"))
                                .label("Open Jellyfin in the browser")
                                .disabled(plain_missing)
                                .on_click(move |_, _, cx| cx.open_url(&page)),
                        )
                        .child(typed)
                        .child(other),
                )
            }
        }
    }
}

fn set(this: &WeakEntity<Connect>, cx: &mut AsyncApp, state: CodeState) {
    let _ = this.update(cx, |this, cx| {
        if let Step::Code(c) = &mut this.step {
            c.state = state;
        }
        cx.notify();
    });
}

fn spaced(code: &str) -> String {
    match code.len() == 6 && code.is_ascii() {
        true => format!("{} {}", &code[..3], &code[3..]),
        false => code.to_owned(),
    }
}

/// An error in words a person can act on.
pub fn explain(e: Error, place: &str) -> String {
    match e {
        Error::NoAnswer => {
            format!("Nothing answers at {place}. Is the server on, and is the address right?")
        }
        Error::NotJellyfin => format!(
            "Something answers at {place}, but it is not Jellyfin. Is a port missing, like :8096?"
        ),
        Error::Certificate => format!(
            "This computer does not trust the certificate of {place}, so the app did not connect."
        ),
        Error::NotSetUp => {
            "This server is new and not set up yet. Finish its setup in the browser first.".into()
        }
        Error::Denied | Error::Gone => format!("{place} did not accept this. Try again."),
        Error::NoSmaller => format!("{place} does not lower the quality for this account."),
        Error::Server(n) => format!("{place} has a problem (error {n}). Try again in a moment."),
    }
}

// The brush strokes of the logo, without the dark tile behind them.
const LINE: &str = include_str!("../assets/icon/line.svg");
const BOWL: &str = include_str!("../assets/icon/bowl.svg");

/// The two strokes, one after the other when the page opens.
fn mark(tall: f32) -> Div {
    let wide = tall * 176. / 184.;
    let one = |line: bool| {
        div().absolute().top_0().left_0().child(ui::drawing(
            if line { LINE } else { BOWL },
            wide,
            tall,
        ))
    };
    div()
        .relative()
        .flex_shrink_0()
        .w(px(wide))
        .h(px(tall))
        .child(one(true).with_animation(
            "line",
            motion::arrive(Duration::from_millis(600)),
            move |d, t| d.left(px((t - 1.) * wide * 0.25)).opacity(t),
        ))
        .child(one(false).with_animation(
            "bowl",
            motion::arrive(Duration::from_millis(1000)),
            move |d, t| {
                // Waits for the line.
                let t = ((t - 0.4) / 0.6).max(0.);
                d.top(px((1. - t) * tall * 0.12)).opacity(t)
            },
        ))
}

const PROMISE: &str = "Browse and play films and shows from your own Jellyfin server.";

/// Who is asking: the logo, the name and what the app does.
fn welcome(wide: bool) -> Div {
    let name = |big: f32| {
        div()
            .text_size(px(big))
            .line_height(px(big * 1.2))
            .font_weight(FontWeight::BOLD)
            .child(crate::APP_NAME)
    };
    let promise = div().text_color(theme::text_2()).child(PROMISE);
    match wide {
        true => v_flex()
            .flex_1()
            .min_w_0()
            .items_start()
            .child(mark(160.))
            .child(name(56.).mt_6())
            .child(
                promise
                    .mt_2()
                    .max_w(px(320.))
                    .text_size(px(ts::SECTION))
                    .line_height(px(28.)),
            ),
        false => h_flex().w_full().gap_4().child(mark(64.)).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(name(ts::TITLE))
                .child(promise),
        ),
    }
}

impl Render for Connect {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (step, content) = match &self.step {
            Step::Address => ("address-step", self.address_step(cx)),
            Step::Code(code) => ("code-step", self.code_step(code, cx)),
            Step::Typed(t) => ("typed-step", self.typed_step(t, cx)),
        };
        let content =
            content
                .max_w(px(480.))
                .with_animation(step, motion::arrive(motion::PAGE), |d, t| d.opacity(t));
        let size = window.viewport_size();
        let wide = size.width >= px(1000.);
        // From the height of the window, not of the content: a longer message
        // must not move the page.
        let top = ((size.height - px(480.)) / 2.).clamp(px(32.), px(240.));
        div()
            .id("connect-page")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .items_center()
                    .pt(top)
                    .pb_8()
                    .px_8()
                    .child(match wide {
                        true => h_flex()
                            .w_full()
                            .max_w(px(1000.))
                            .items_start()
                            .gap(px(80.))
                            .child(welcome(true))
                            .child(div().w(px(480.)).flex_shrink_0().child(content)),
                        false => v_flex()
                            .w_full()
                            .max_w(px(480.))
                            .gap_8()
                            .child(welcome(false))
                            .child(content),
                    }),
            )
    }
}
