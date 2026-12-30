//! Fast desktop client for Jellyfin.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod browse;
mod connect;
mod console;
mod debug;
mod desk;
mod details;
mod discover;
#[cfg(any(test, debug_assertions))]
mod fake;
#[cfg(test)]
mod journeys;
mod lang;
mod library;
#[cfg(debug_assertions)]
mod measure;
mod media;
mod motion;
mod mpv;
mod pictures;
mod player;
mod session;
mod settings;
mod shell;
mod theme;
mod ui;

use gpui_kit::prelude::*;
use gpui_kit::*;

/// The name people see, in the window and in the server's list of devices.
pub const APP_NAME: &str = "Kinocta";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const HOME: &str = "https://github.com/noorshikalgar/kinocta";

fn main() {
    // The uninstaller asks for this when the person wants nothing left.
    if std::env::args().any(|a| a == "--forget-sign-in") {
        return session::Store::open().erase();
    }
    #[cfg(debug_assertions)]
    if let Some(port) = std::env::args().skip_while(|a| a != "--fake-server").nth(1) {
        let fake = fake::Fake::on(&format!("127.0.0.1:{port}"));
        fake.answer_search();
        println!("fake server on {}", fake.address());
        loop {
            std::thread::park();
        }
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--pictures") {
        return measure::pictures();
    }
    #[cfg(debug_assertions)]
    if let Some(show) = std::env::args().skip_while(|a| a != "--tidy").nth(1) {
        return measure::tidy(&show);
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--session") {
        return measure::session();
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--collections") {
        return measure::collections();
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--chapters") {
        return measure::chapters();
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--marks") {
        return measure::marks();
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--smaller") {
        return measure::smaller();
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--subtitled") {
        return measure::subtitled();
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--measure") {
        return measure::run();
    }
    // `off`, or an address to ask instead of the whole network.
    let ask = match std::env::var("KINOCTA_SEARCH") {
        Ok(s) => s.parse().ok(),
        Err(_) => Some(discover::everybody()),
    };
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::apply(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(size(px(1280.), px(800.)), cx)),
                window_min_size: Some(size(px(760.), px(560.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(APP_NAME.into()),
                    ..gpui_kit::component::TitleBar::title_bar_options()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| shell::Shell::new(session::Store::open(), ask, window, cx))
            })
            .expect("could not open the window");
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
}
