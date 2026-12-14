//! Librarian: the library as a canvas, with the relay running inside the app.

// On Windows, a window app rather than one that opens a console beside its window.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod input;
#[cfg_attr(not(target_os = "macos"), path = "player_elsewhere.rs")]
mod player;
mod theme;
mod update;
mod view;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{
    App, Application, Bounds, Context, Focusable, KeyBinding, Menu, MenuItem, OsAction, TitlebarOptions, Window, WindowBounds, WindowOptions, div, point,
    prelude::*, px, size,
};
use librarian::client::Client;

use crate::{
    theme::Theme,
    update::Updates,
    view::{AddFiles, Ask, CheckForUpdates, CloseWindow, ConnectAgent, DeleteSelected, Dismiss, GoUp, Library, NewFolder, OpenInBrowser, Quit, SeeAll, ShowDeleted, Tidy, ZoomIn, ZoomOut},
};

/// Finds the relay for this data folder, and starts one inside this process when none answers.
/// The relay then serves the command line and agents for as long as the app is running.
fn connect(data: &Path, port: u16) -> Result<Client, String> {
    let url = format!("http://127.0.0.1:{port}");
    let answers = |client: &Client| client.get("/api/status").is_ok();
    if let Ok(client) = Client::new(&url, data, None) {
        if answers(&client) {
            return Ok(client);
        }
    }
    let relay = librarian::relay(data, port, None, None)?;
    let (failed, failure) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Err(e) = librarian::serve(relay) {
            let _ = failed.send(e);
        }
    });
    let client = Client::new(&url, data, None)?;
    for _ in 0..50 {
        if answers(&client) {
            return Ok(client);
        }
        if let Ok(e) = failure.try_recv() {
            return Err(format!("{e}. Another program, or a relay for a different library, may be using that port."));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("The relay did not start on port {port}."))
}

/// Shown instead of the library when there is no relay to show it from.
struct Trouble(String);

impl Render for Trouble {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let th = Theme::of(window.appearance());
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .p(px(40.))
            .bg(th.paper)
            .text_color(th.ink)
            .child(div().text_size(px(16.)).child("Librarian could not open your library"))
            .child(div().text_size(px(13.)).text_color(th.dim).child(self.0.clone()))
    }
}

fn open_window(relay: &Result<Client, String>, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1120.), px(740.)), cx))),
        window_min_size: Some(size(px(760.), px(520.))),
        titlebar: Some(TitlebarOptions { title: Some("Librarian".into()), appears_transparent: true, traffic_light_position: Some(point(px(18.), px(19.))) }),
        // On Linux, how the desktop matches the window to librarian.desktop and its icon.
        app_id: Some("librarian".into()),
        ..Default::default()
    };
    let opened = match relay.clone() {
        Ok(client) => cx
            .open_window(options, |window, cx| {
                let library = cx.new(|cx| Library::new(client, window, cx));
                window.focus(&library.focus_handle(cx));
                library
            })
            .map(|_| ()),
        Err(why) => cx.open_window(options, |_, cx| cx.new(|_| Trouble(why))).map(|_| ()),
    };
    if let Err(e) = opened {
        eprintln!("Librarian could not open a window: {e}");
    }
}

fn menus() -> Vec<Menu> {
    vec![
        Menu {
            name: "Librarian".into(),
            items: vec![
                MenuItem::action("Check for Updates…", CheckForUpdates),
                MenuItem::separator(),
                MenuItem::action("Connect an Agent…", ConnectAgent),
                MenuItem::action("Open in Browser", OpenInBrowser),
                MenuItem::separator(),
                MenuItem::action("Quit Librarian", Quit),
            ],
        },
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("Add Files…", AddFiles),
                MenuItem::action("New Folder", NewFolder),
                MenuItem::separator(),
                MenuItem::action("Delete", DeleteSelected),
                MenuItem::separator(),
                MenuItem::action("Close Window", CloseWindow),
            ],
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
                MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
                MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
                MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
            ],
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action("Find or Do Anything…", Ask),
                MenuItem::separator(),
                MenuItem::action("See Everything", SeeAll),
                MenuItem::action("Zoom In", ZoomIn),
                MenuItem::action("Zoom Out", ZoomOut),
                MenuItem::action("Tidy This Board", Tidy),
                MenuItem::separator(),
                MenuItem::action("Enclosing Folder", GoUp),
                MenuItem::action("Deleted", ShowDeleted),
            ],
        },
    ]
}

fn main() {
    let home = dirs::home_dir().unwrap_or_else(|| ".".into());
    let data = std::env::var("LIBRARIAN_DATA").map(PathBuf::from).unwrap_or_else(|_| home.join(".librarian"));
    let port = std::env::var("LIBRARIAN_PORT").ok().and_then(|port| port.parse().ok()).unwrap_or(7777);

    let relay = connect(&data, port);
    let app = Application::new();
    // Closing the window leaves the app, and so the relay, running. Clicking the Dock icon brings
    // the window back.
    app.on_reopen({
        let relay = relay.clone();
        move |cx| {
            if cx.windows().is_empty() {
                open_window(&relay, cx);
            }
        }
    });
    app.run(move |cx: &mut App| {
        // A Mac draws text in its own fonts. Elsewhere the app brings two: IBM Plex Sans, which gpui
        // takes as the system font away from macOS, and DejaVu Sans Mono, Menlo's source, whose
        // letters are as wide as Menlo's, so text is laid out the same.
        #[cfg(not(target_os = "macos"))]
        cx.text_system()
            .add_fonts(
                [
                    include_bytes!("../fonts/IBMPlexSans-Regular.ttf").as_slice(),
                    include_bytes!("../fonts/IBMPlexSans-Italic.ttf"),
                    include_bytes!("../fonts/IBMPlexSans-Medium.ttf"),
                    include_bytes!("../fonts/IBMPlexSans-SemiBold.ttf"),
                    include_bytes!("../fonts/IBMPlexSans-Bold.ttf"),
                    include_bytes!("../fonts/IBMPlexSans-BoldItalic.ttf"),
                    include_bytes!("../fonts/DejaVuSansMono.ttf"),
                    include_bytes!("../fonts/DejaVuSansMono-Bold.ttf"),
                ]
                .into_iter()
                .map(Into::into)
                .collect(),
            )
            .expect("the bundled fonts load");
        input::bind_keys(cx);
        cx.bind_keys([
            KeyBinding::new("secondary-q", Quit, None),
            KeyBinding::new("secondary-w", CloseWindow, None),
            KeyBinding::new("secondary-o", AddFiles, None),
            KeyBinding::new("secondary-shift-n", NewFolder, None),
            KeyBinding::new("secondary-k", Ask, None),
            KeyBinding::new("secondary-f", Ask, None),
            KeyBinding::new("secondary-0", SeeAll, None),
            KeyBinding::new("secondary-=", ZoomIn, None),
            KeyBinding::new("secondary-+", ZoomIn, None),
            KeyBinding::new("secondary--", ZoomOut, None),
            KeyBinding::new("secondary-shift-t", Tidy, None),
            KeyBinding::new("secondary-up", GoUp, None),
            KeyBinding::new("secondary-shift-d", ShowDeleted, None),
            KeyBinding::new("secondary-backspace", DeleteSelected, None),
            KeyBinding::new("escape", Dismiss, None),
        ]);
        cx.set_menus(menus());
        cx.on_action(|_: &Quit, cx| cx.quit());
        Updates::init(cx);
        cx.on_action(|_: &CheckForUpdates, cx| Updates::get(cx).update(cx, |updates, cx| updates.check(true, cx)));
        open_window(&relay, cx);
        cx.activate(true);
    });
}
