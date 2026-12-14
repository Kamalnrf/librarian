//! The library window: one canvas, and nothing else until it is asked for.
//!
//! Everything shown comes from the relay's HTTP API and every change goes back through it, the
//! same way the relay's web page works, so this window could show a relay on another machine.
//! Where things go and how they move is decided by `librarian-canvas`, which the page's own rules
//! are checked against; this file and the ones under it draw that and pass the pointer on.

mod board;
mod chrome;
mod draw;
mod field;
mod viewer;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures::{StreamExt, channel::mpsc};
use gpui::{
    App, Bounds, Context, DispatchPhase, Div, ElementId, Entity, FocusHandle, Focusable, Image, ImageFormat, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, PathPromptOptions, Pixels,
    Point, Stateful, Subscription, Task, Window, actions, canvas, div, prelude::*, px,
};
use librarian::client::{Client, encode, walk};
use librarian_canvas::{
    kinds::{Kind, jpeg_size, kind_of, ratio_of},
    layout::Win,
    model::{Folder, Item},
    scene::{Dropped, Hit, Place, ROOT, Scene, Zone},
    spring::{self, Body},
    text,
    view::Frame,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::{
    input::{self, TextInput},
    theme::Theme,
    update::{Phase, Updates},
};
use draw::{Cover, Covers, Doc, Docs};

actions!(
    library,
    [Quit, CloseWindow, AddFiles, NewFolder, Tidy, SeeAll, ZoomIn, ZoomOut, GoUp, ShowDeleted, Ask, OpenInBrowser, DeleteSelected, Dismiss, ConnectAgent, CheckForUpdates]
);

/// A press of the pointer, from when it goes down to when it is let go.
struct Press {
    at: (f64, f64),
    hit: Hit,
    mode: Mode,
    /// Where the pointer has just been, to know how fast the view is let go.
    trail: Vec<(Instant, f64, f64)>,
}

enum Mode {
    /// It has not moved far enough to mean anything but a click.
    Still,
    /// It moves the view, which was here when it took hold.
    Pan(f64, f64),
    /// It carries a card.
    Drag,
}

/// The name that is being typed.
#[derive(Clone, Copy, PartialEq)]
enum Naming {
    /// Under a card, on a board.
    Card(i64, i64),
    /// Above an open folder.
    Sheet(i64),
    /// Beside an open file.
    Title(i64),
}

impl Naming {
    fn id(self) -> i64 {
        match self {
            Naming::Card(_, id) | Naming::Sheet(id) | Naming::Title(id) => id,
        }
    }
}

/// How to take back what a note says was done.
enum Undo {
    /// Bring back something deleted.
    Restore(i64, String),
    /// Put a board's things back where they were.
    Places(i64, Vec<Place>),
}

struct Toast {
    text: String,
    undo: Option<Undo>,
    n: u64,
}

/// What one reading of the relay brought back.
struct Loaded {
    boards: Vec<(i64, Result<Folder, String>)>,
    deleted: Option<Result<Vec<Item>, String>>,
    covers: Vec<Fetched>,
}

/// A cover, by the version it is of. Without bytes there is none to draw.
type Fetched = (i64, ImageFormat, Option<Vec<u8>>);

pub struct Library {
    client: Client,
    focus: FocusHandle,
    /// The field's line of text.
    ask: Entity<TextInput>,
    rename: Entity<TextInput>,
    scene: Scene,
    last_frame: Instant,
    covers: Covers,
    docs: Docs,
    /// Versions an agent added that have been opened here.
    seen: HashSet<i64>,
    loading: bool,
    /// The relay changed while it was being read, so it is read again.
    again: bool,
    press: Option<Press>,
    /// The card the pointer is over: its board and itself.
    hover: Option<(i64, i64)>,
    /// How far each card that the pointer is or was over has come up, from 0 to 1.
    lifts: HashMap<(i64, i64), Body<1>>,
    /// Pictures that will not be drawn again, to be let go of when the window is next drawn.
    trash: Vec<Arc<Image>>,
    naming: Option<Naming>,
    /// A folder that was just made, to be named once it is on its board.
    name_next: Option<i64>,
    /// What is happening, in a line at the bottom.
    note: String,
    toast: Option<Toast>,
    toasts: u64,
    adding: usize,
    /// Where files held over the window would go.
    dropping: Option<Zone>,
    /// The parts of the path as they were last drawn: the folder, where it is, and its name.
    crumbs: Rc<RefCell<Vec<(i64, Bounds<Pixels>, String)>>>,
    field: Option<field::Field>,
    viewer: Option<viewer::Viewer>,
    /// How to connect an agent is showing.
    how: bool,
    /// A newer version, as the mark in the corner says it.
    updates: Entity<Updates>,
    /// What the mark said when it was last drawn, kept to fade out with once there is nothing to say.
    mark_said: Option<Phase>,
    /// The mark's width, how far it is shown, and how far what it says has come in, each from 0
    /// to 1.
    mark_w: Body<1>,
    mark_on: Body<1>,
    mark_in: Body<1>,
    /// How wide what the mark says was laid out, when it was last drawn.
    mark_fits: Rc<Cell<f32>>,
    _work: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

fn parse<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| format!("The relay sent something this app does not understand: {e}"))
}

fn name_of(path: &Path) -> Result<String, String> {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).ok_or_else(|| format!("{} has no name", path.display()))
}

fn join(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

fn xy(point: Point<Pixels>) -> (f64, f64) {
    (f64::from(f32::from(point.x)), f64::from(f32::from(point.y)))
}

/// Something to click. It keeps the click from whatever is under it.
fn button(id: impl Into<ElementId>) -> Stateful<Div> {
    div().id(id).occlude().cursor_pointer()
}

/// Where a thing is, as it is said beside it. What is in the Inbox is on the library's board.
fn place_of(it: &Item) -> String {
    let folder = it.path.as_deref().and_then(|path| path.rsplit_once('/')).map_or("", |(folder, _)| folder);
    let folder = folder.strip_prefix("/Inbox").filter(|rest| rest.is_empty() || rest.starts_with('/')).unwrap_or(folder);
    let said = folder.trim_start_matches('/').replace('/', " › ");
    if said.is_empty() { "Library".into() } else { said }
}

fn spots(places: &[Place]) -> Value {
    json!({ "spots": places.iter().map(|(id, x, y)| json!([id, x, y])).collect::<Vec<_>>() })
}

/// Follows the relay's change stream and says so each time something changed. Runs on its own
/// thread until the window that listens is gone.
fn follow(client: Client, changed: mpsc::UnboundedSender<()>) {
    while !changed.is_closed() {
        if let Ok(stream) = client.events() {
            // Changes may have been missed while the stream was down.
            let _ = changed.unbounded_send(());
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { break };
                if changed.is_closed() {
                    return;
                }
                if line.starts_with("data:") && changed.unbounded_send(()).is_err() {
                    return;
                }
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// A picture that is drawn from its own bytes when the relay made no cover of it.
fn as_is(mime: &str) -> Option<ImageFormat> {
    Some(match mime {
        "image/svg+xml" => ImageFormat::Svg,
        "image/gif" => ImageFormat::Gif,
        "image/webp" => ImageFormat::Webp,
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/bmp" => ImageFormat::Bmp,
        _ => return None,
    })
}

/// Fetches the covers of these things, and of what their cards show inside them, that are not
/// already held. A few at a time, so a board of photos does not wait on one after the other.
fn fetch_covers<'a>(client: &Client, items: impl IntoIterator<Item = &'a Item>, have: &HashSet<i64>) -> Vec<Fetched> {
    let mut asked = HashSet::new();
    let mut wants = vec![];
    let mut out = vec![];
    for it in items.into_iter().flat_map(|it| std::iter::once(it).chain(&it.inside)) {
        let Some(head) = it.head.filter(|head| !it.is_folder() && !have.contains(head)) else { continue };
        let kind = kind_of(it);
        if !kind.drawn() || !asked.insert(head) {
            continue;
        }
        match as_is(&it.mime).filter(|_| kind == Kind::Image) {
            _ if it.cover == "image" => wants.push((head, ImageFormat::Jpeg, format!("/api/cover/{}", it.id))),
            Some(format) => wants.push((head, format, format!("/api/file/{}?version={head}", it.id))),
            // A video or a PDF the relay could not draw has nothing to show.
            None => out.push((head, ImageFormat::Jpeg, None)),
        }
    }
    let queue = Mutex::new(wants.into_iter());
    let got = Mutex::new(out);
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                loop {
                    let Some((head, format, path)) = queue.lock().unwrap().next() else { break };
                    let bytes = client.bytes(&path).ok().filter(|bytes| !bytes.is_empty());
                    got.lock().unwrap().push((head, format, bytes));
                }
            });
        }
    });
    got.into_inner().unwrap()
}

fn load(client: &Client, open: Vec<i64>, deleted: bool, have: HashSet<i64>) -> Loaded {
    let boards: Vec<(i64, Result<Folder, String>)> = open.into_iter().map(|id| (id, client.get(&format!("/api/folder/{id}")).and_then(parse::<Folder>))).collect();
    let deleted = deleted.then(|| client.get("/api/deleted").and_then(parse::<Vec<Item>>));
    let shown = boards.iter().filter_map(|(_, data)| data.as_ref().ok()).flat_map(|data| data.items.iter().chain(data.inbox.iter().flat_map(|inbox| &inbox.items)));
    let covers = fetch_covers(client, shown.chain(deleted.iter().flatten().flatten()), &have);
    Loaded { boards, deleted, covers }
}

/// Adds files and folders from this Mac. Runs off the main thread. One file that fails does not
/// stop the others. Dropped on a board, each lands a little down and right of the one before.
fn upload(client: &Client, paths: Vec<PathBuf>, into: i64, into_path: &str, at: Option<(f64, f64)>, keep: Vec<Place>) -> Result<String, String> {
    if !keep.is_empty() {
        client.post("/api/place", &spots(&keep))?;
    }
    let mut added = 0;
    let mut failed = vec![];
    for (n, path) in paths.iter().enumerate() {
        let spot = |mut body: Value| {
            if let Some((x, y)) = at {
                body["x"] = json!((x + n as f64 * 26.).round());
                body["y"] = json!((y + n as f64 * 26.).round());
            }
            body
        };
        let name = name_of(path)?;
        if !path.is_dir() {
            match client.put_at(path, spot(json!({ "parent": into, "name": name }))) {
                Ok(_) => added += 1,
                Err(e) => failed.push(e),
            }
            continue;
        }
        let mut found = vec![];
        if let Err(e) = walk(path, name.clone(), &mut found) {
            failed.push(format!("{}: {e}", path.display()));
            continue;
        }
        // Making the folder first gives it the place it was dropped on, and keeps an empty one.
        let made = match at {
            Some(_) => client.post("/api/mkdir", &spot(json!({ "parent": into, "name": name }))).ok().and_then(|made| made["name"].as_str().map(str::to_string)),
            None => None,
        };
        let under = join(into_path, made.as_deref().unwrap_or(&name));
        for (file, relative) in found {
            let inside = relative.strip_prefix(&format!("{name}/")).unwrap_or(&relative);
            match client.put(&file, &join(&under, inside)) {
                Ok(_) => added += 1,
                Err(e) => failed.push(e),
            }
        }
    }
    let done = format!("Added {}.", librarian_canvas::model::plural(added, "file"));
    match failed.first() {
        None => Ok(done),
        Some(first) => Err(format!("{done} {} not added: {first}", librarian_canvas::model::plural(failed.len() as i64, "file"))),
    }
}

fn seen_file() -> Option<PathBuf> {
    dirs::config_dir().map(|config| config.join("Librarian/seen.json"))
}

/// Whether this Mac is set to reduce motion. When the setting cannot be read, things move.
fn calm() -> bool {
    let read = std::process::Command::new("defaults").args(["read", "com.apple.universalaccess", "reduceMotion"]).output();
    read.is_ok_and(|out| out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "1")
}

impl Library {
    pub fn new(client: Client, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ask = cx.new(|cx| TextInput::new("Find a file, go to a folder, or run a command", cx));
        let rename = cx.new(|cx| TextInput::new("Name", cx));
        let updates = Updates::get(cx);
        let subscriptions = vec![
            cx.observe(&updates, |_, _, cx| cx.notify()),
            cx.observe_in(&ask, window, |this: &mut Self, _, window, cx| this.typed(window, cx)),
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            // Clicking anywhere else keeps the name that was typed.
            cx.on_blur(&rename.focus_handle(cx), window, |this, window, cx| this.finish_naming(true, window, cx)),
        ];
        let (changed, mut changes) = mpsc::unbounded();
        let stream = client.clone();
        std::thread::spawn(move || follow(stream, changed));
        let live = cx.spawn(async move |this, cx| {
            while changes.next().await.is_some() {
                if this.update(cx, |this, cx| this.reload(cx)).is_err() {
                    break;
                }
            }
        });
        let size = window.viewport_size();
        let mut scene = Scene::new(Win { w: f64::from(f32::from(size.width)), h: f64::from(f32::from(size.height)) });
        scene.motion = !calm();
        let seen = seen_file().and_then(|file| std::fs::read(file).ok()).and_then(|bytes| serde_json::from_slice::<Vec<i64>>(&bytes).ok()).unwrap_or_default();
        let mut this = Library {
            client,
            focus: cx.focus_handle(),
            ask,
            rename,
            scene,
            last_frame: Instant::now(),
            covers: HashMap::new(),
            docs: HashMap::new(),
            seen: seen.into_iter().collect(),
            loading: false,
            again: false,
            press: None,
            hover: None,
            lifts: HashMap::new(),
            trash: vec![],
            naming: None,
            name_next: None,
            note: String::new(),
            toast: None,
            toasts: 0,
            adding: 0,
            dropping: None,
            crumbs: Rc::default(),
            field: None,
            viewer: None,
            how: false,
            updates,
            mark_said: None,
            mark_w: Body::new([32.], spring::LAYOUT),
            mark_on: Body::new([0.], spring::OPEN).fine(0, 0.002),
            mark_in: Body::new([1.], spring::OPEN).fine(0, 0.002),
            mark_fits: Rc::default(),
            _work: vec![live],
            _subscriptions: subscriptions,
        };
        this.reload(cx);
        this
    }

    /// Asks the relay for something off the main thread and takes its answer back on it.
    fn call<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Client) -> Result<T, String> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T, String>, &mut Context<Self>) + 'static,
    ) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let reply = cx.background_spawn(async move { work(&client) }).await;
            this.update(cx, |this, cx| {
                done(this, reply, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Makes a change, says how it went, and shows the library as it now is. A refusal is shown,
    /// never swallowed.
    fn act(&mut self, cx: &mut Context<Self>, said: Option<String>, undo: Option<Undo>, work: impl FnOnce(&Client) -> Result<Value, String> + Send + 'static) {
        self.call(cx, work, move |this, reply, cx| {
            match (reply, said) {
                (Ok(_), Some(said)) => this.say(said, undo, cx),
                (Ok(_), None) => {}
                (Err(e), _) => this.say(e, None, cx),
            }
            this.reload(cx);
        });
    }

    /// Says something in a line that goes away by itself.
    fn say(&mut self, text: impl Into<String>, undo: Option<Undo>, cx: &mut Context<Self>) {
        self.toasts += 1;
        let n = self.toasts;
        let stays = Duration::from_secs(if undo.is_some() { 9 } else { 5 });
        self.toast = Some(Toast { text: text.into(), undo, n });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(stays).await;
            this.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|toast| toast.n == n) {
                    this.toast = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        match self.toast.take().and_then(|toast| toast.undo) {
            Some(Undo::Restore(id, name)) => self.act(cx, Some(format!("Brought back {name}.")), None, move |client| client.post("/api/restore", &json!({ "id": id }))),
            Some(Undo::Places(board, places)) => {
                self.scene.put(board, &places);
                self.act(cx, None, None, move |client| client.post("/api/place", &spots(&places)));
            }
            None => {}
        }
        cx.notify();
    }

    /// Reads every open board again, so each shows what the relay now holds.
    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            self.again = true;
            return;
        }
        self.loading = true;
        let (open, deleted) = (self.scene.open(), self.scene.deleted());
        let have = self.covers.keys().copied().collect();
        self.call(
            cx,
            move |client| Ok(load(client, open, deleted, have)),
            |this, reply, cx| {
                this.loading = false;
                if let Ok(loaded) = reply {
                    this.loaded(loaded, cx);
                }
                if std::mem::take(&mut this.again) {
                    this.reload(cx);
                }
            },
        );
    }

    fn keep_covers(&mut self, covers: Vec<Fetched>) {
        for (head, format, bytes) in covers {
            let ratio = bytes.as_deref().filter(|_| format == ImageFormat::Jpeg).and_then(jpeg_size).and_then(|(w, h)| ratio_of(w, h));
            match bytes {
                Some(bytes) => {
                    if let Some(ratio) = ratio {
                        self.scene.set_ratio(head, Some(ratio));
                    }
                    self.covers.insert(head, Cover::Ready(Arc::new(Image::from_bytes(format, bytes))));
                }
                None => {
                    self.scene.set_ratio(head, None);
                    self.covers.insert(head, Cover::Failed);
                }
            }
        }
    }

    fn loaded(&mut self, loaded: Loaded, cx: &mut Context<Self>) {
        // A card that is being carried or named stays as it is until that is over.
        if self.scene.dragging() || self.naming.is_some() {
            self.again = true;
            return;
        }
        self.keep_covers(loaded.covers);
        for (id, reply) in loaded.boards {
            match reply {
                Ok(data) => self.scene.adopt(id, data),
                Err(e) if id == ROOT => self.say(e, None, cx),
                // The folder was deleted or moved away from somewhere else.
                Err(_) => self.scene.fold(id),
            }
        }
        match loaded.deleted {
            Some(Ok(items)) if self.scene.deleted() => self.scene.show_deleted(Some(items)),
            _ => self.scene.relayout(false),
        }
        self.read_docs();
        self.viewer_follows(cx);
        cx.notify();
    }

    /// Reads the start of every text file on the canvas into what its card draws.
    fn read_docs(&mut self) {
        let mut new = vec![];
        for board in self.scene.open() {
            for it in self.scene.items(board) {
                let kind = kind_of(it);
                if let Some(head) = it.head.filter(|head| kind.texty() && !self.docs.contains_key(head)) {
                    new.push((head, Arc::new(Doc::read(kind, &it.name, text::whole(it.peek.as_deref().unwrap_or_default())))));
                }
            }
        }
        self.docs.extend(new);
    }

    /// What an agent added is marked until it has been opened here.
    fn unseen(&self, it: &Item) -> bool {
        if it.is_folder() {
            return it.inside.iter().any(|inside| self.unseen(inside));
        }
        it.agent && it.head.is_some_and(|head| !self.seen.contains(&head))
    }

    fn saw(&mut self, it: &Item) {
        let Some(head) = it.head.filter(|_| self.unseen(it)) else { return };
        self.seen.insert(head);
        // Versions are numbered as they are made, so the largest are the newest.
        let mut kept: Vec<i64> = self.seen.iter().copied().collect();
        kept.sort_unstable();
        let kept = &kept[kept.len().saturating_sub(3000)..];
        if let Some(file) = seen_file() {
            let _ = file.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(file, serde_json::to_vec(kept).unwrap_or_default());
        }
    }

    // Names

    fn start_naming(&mut self, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        let name = match naming {
            Naming::Card(board, id) => self.scene.find(board, id).map(|it| it.name.clone()),
            Naming::Sheet(id) => self.scene.board(id).map(|board| board.data.folder.name.clone()),
            Naming::Title(id) => self.viewer.as_ref().filter(|viewer| viewer.item.id == id).map(|viewer| viewer.item.name.clone()),
        };
        let Some(name) = name else { return };
        self.naming = Some(naming);
        self.rename.update(cx, |field, cx| field.set_text(&name, cx));
        window.focus(&self.rename.focus_handle(cx));
        cx.notify();
    }

    fn finish_naming(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = self.naming.take() else { return };
        if self.rename.focus_handle(cx).is_focused(window) {
            window.focus(&self.focus);
        }
        if self.note.starts_with("Folder made") {
            self.note.clear();
        }
        let id = naming.id();
        let name = self.rename.read(cx).text().trim().to_string();
        let was = match naming {
            Naming::Card(board, id) => self.scene.find(board, id).map(|it| it.name.clone()),
            Naming::Sheet(id) => self.scene.board(id).map(|board| board.data.folder.name.clone()),
            Naming::Title(_) => self.viewer.as_ref().map(|viewer| viewer.item.name.clone()),
        };
        if keep && !name.is_empty() && was.as_deref() != Some(name.as_str()) {
            self.act(cx, None, None, move |client| client.post("/api/move", &json!({ "id": id, "name": name })));
        } else if std::mem::take(&mut self.again) {
            self.reload(cx);
        }
        cx.notify();
    }

    // What can be done to a board

    fn new_folder(&mut self, cx: &mut Context<Self>) {
        let board = self.scene.top();
        let Some((places, x, y)) = self.scene.new_folder(board) else { return };
        self.call(
            cx,
            move |client| {
                if !places.is_empty() {
                    client.post("/api/place", &spots(&places))?;
                }
                client.post("/api/mkdir", &json!({ "parent": board, "name": "New folder", "x": x, "y": y }))
            },
            |this, reply, cx| {
                match reply {
                    Ok(made) => {
                        this.name_next = made["id"].as_i64();
                        this.note = "Folder made. Type a name, then press Enter.".into();
                    }
                    Err(e) => this.say(e, None, cx),
                }
                this.reload(cx);
            },
        );
    }

    fn tidy(&mut self, cx: &mut Context<Self>) {
        let board = self.scene.top();
        let Some((places, was)) = self.scene.tidy(board) else { return };
        self.act(cx, Some("Tidied into columns.".into()), was.map(|was| Undo::Places(board, was)), move |client| client.post("/api/place", &spots(&places)));
        cx.notify();
    }

    fn delete(&mut self, board: i64, id: i64, cx: &mut Context<Self>) {
        let Some(it) = self.scene.find(board, id).cloned() else { return };
        if self.scene.deleted() {
            return;
        }
        if self.viewer.as_ref().is_some_and(|viewer| viewer.item.id == id) {
            self.close_viewer(cx);
        }
        let inside = if it.is_folder() && it.count > 0 { format!(" and the {} in it", librarian_canvas::model::plural(it.count, "item")) } else { String::new() };
        self.act(cx, Some(format!("Deleted {}{inside}.", it.name)), Some(Undo::Restore(id, it.name.clone())), move |client| client.post("/api/delete", &json!({ "id": id })));
    }

    /// Tells the relay what letting go of a card did.
    fn dropped(&mut self, dropped: Dropped, cx: &mut Context<Self>) {
        match dropped {
            Dropped::Nothing => {
                if std::mem::take(&mut self.again) {
                    self.reload(cx);
                }
            }
            Dropped::Into { id, parent, said } => self.act(cx, Some(said), None, move |client| client.post("/api/move", &json!({ "id": id, "parent": parent }))),
            Dropped::Pair { board, places, at, children, from } => self.call(
                cx,
                move |client| {
                    if !places.is_empty() {
                        client.post("/api/place", &spots(&places))?;
                    }
                    client.post("/api/mkdir", &json!({ "parent": board, "name": "New folder", "x": at.0, "y": at.1, "children": children }))
                },
                move |this, reply, cx| {
                    match reply.map(|made| made["id"].as_i64()) {
                        Ok(Some(made)) => {
                            // The folder grows out of where the two came together.
                            this.scene.spawn(made, from);
                            this.name_next = Some(made);
                            this.note = "Folder made. Type a name, then press Enter.".into();
                        }
                        Ok(None) => {}
                        Err(e) => this.say(e, None, cx),
                    }
                    this.reload(cx);
                },
            ),
            Dropped::Placed { places, moved } => self.act(cx, None, None, move |client| {
                if !places.is_empty() {
                    client.post("/api/place", &spots(&places))?;
                }
                match moved {
                    Some((id, parent, x, y)) => client.post("/api/move", &json!({ "id": id, "parent": parent, "x": x, "y": y })),
                    None => Ok(Value::Null),
                }
            }),
        }
    }

    /// Adds files from this Mac to a folder, at a place on its board when they were dropped on one.
    fn add(&mut self, paths: Vec<PathBuf>, zone: Zone, cx: &mut Context<Self>) {
        let keep = zone.at.map(|(board, ..)| self.scene.settle_for_drop(board)).unwrap_or_default();
        let at = zone.at.map(|(_, x, y)| (x, y));
        self.adding += 1;
        self.call(
            cx,
            move |client| upload(client, paths, zone.into, &zone.path, at, keep),
            |this, reply, cx| {
                this.adding -= 1;
                this.say(reply.unwrap_or_else(|e| e), None, cx);
                this.reload(cx);
            },
        );
        cx.notify();
    }

    fn choose_files(&mut self, cx: &mut Context<Self>) {
        let board = self.scene.top();
        let Some(path) = self.scene.board(board).map(|board| board.data.folder.path.clone().unwrap_or_else(|| "/".into())) else { return };
        if self.scene.deleted() {
            return;
        }
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: true, multiple: true, prompt: Some("Add".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                this.update(cx, |this, cx| {
                    // They come up from the line at the bottom.
                    let win = this.scene.win;
                    this.scene.dealt = Some(Frame { left: win.w / 2. - 15., top: win.h - 70., w: 30., h: 30. });
                    this.add(paths, Zone { into: board, path, at: None, frame: this.scene.board_frame(board) }, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    // Going somewhere

    /// Shows a folder: what is open and not on the way to it closes, and the rest of the way
    /// opens. With `then`, the file of that name on its board is then opened.
    fn go(&mut self, id: i64, then: Option<i64>, cx: &mut Context<Self>) {
        let inbox = self.scene.board(ROOT).and_then(|board| board.data.inbox.as_ref().map(|inbox| inbox.id));
        self.call(
            cx,
            move |client| {
                let mut data = HashMap::new();
                if id == ROOT || Some(id) == inbox {
                    return Ok((vec![], data));
                }
                let last: Folder = client.get(&format!("/api/folder/{id}")).and_then(parse)?;
                let path: Vec<i64> = last.crumbs.iter().skip(1).map(|(id, _)| *id).filter(|id| Some(*id) != inbox).collect();
                // The card of the folder above shows only the first things in it, so each is asked for.
                for on_the_way in &path[..path.len().saturating_sub(1)] {
                    data.insert(*on_the_way, client.get(&format!("/api/folder/{on_the_way}")).and_then(parse::<Folder>)?);
                }
                data.insert(id, last);
                Ok((path, data))
            },
            move |this, reply, cx| {
                let Ok((path, data)) = reply else { return this.say("That folder is not there any more.", None, cx) };
                if this.scene.deleted() {
                    this.scene.show_deleted(None);
                }
                if !this.scene.go(&path, data) {
                    this.say("That folder is not there any more.", None, cx);
                }
                this.read_docs();
                if let Some(file) = then {
                    let board = path.last().copied().unwrap_or(ROOT);
                    match this.scene.find(board, file).is_some() {
                        true => this.open_viewer(board, file, cx),
                        false => this.say("That file is not there any more.", None, cx),
                    }
                }
                this.reload(cx);
            },
        );
    }

    fn go_up(&mut self, cx: &mut Context<Self>) {
        if self.scene.deleted() {
            return self.show_deleted(cx);
        }
        if let Some(top) = self.scene.way().last() {
            self.scene.fold(*top);
            cx.notify();
        }
    }

    fn show_deleted(&mut self, cx: &mut Context<Self>) {
        if self.scene.deleted() {
            self.scene.show_deleted(None);
            self.reload(cx);
            return cx.notify();
        }
        self.close_viewer(cx);
        self.call(
            cx,
            |client| {
                let items: Vec<Item> = client.get("/api/deleted").and_then(parse)?;
                let covers = fetch_covers(client, &items, &HashSet::new());
                Ok((items, covers))
            },
            |this, reply, cx| match reply {
                Ok((items, covers)) => {
                    this.keep_covers(covers);
                    if let Some(open) = this.scene.way().first().copied() {
                        this.scene.fold(open);
                    }
                    this.scene.show_deleted(Some(items));
                    this.read_docs();
                }
                Err(e) => this.say(e, None, cx),
            },
        );
    }

    /// Escape takes back the last thing that came up.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.how {
            self.how = false;
        } else if self.field.is_some() {
            self.close_field(window, cx);
        } else if self.naming.is_some() {
            self.finish_naming(false, window, cx);
        } else if self.scene.dragging() {
            self.press = None;
            let dropped = self.scene.end_drag(true);
            self.dropped(dropped, cx);
        } else if self.viewer.is_some() {
            self.close_viewer(cx);
        } else if let Some(top) = self.scene.way().last() {
            self.scene.fold(*top);
        } else if self.scene.deleted() {
            self.show_deleted(cx);
        }
        cx.notify();
    }

    /// Keys that are not commands: the arrows move the view or the row, and anything typed on the
    /// canvas is the start of a search.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let held = event.keystroke.modifiers;
        if self.field.is_some() {
            match key {
                "up" => self.point(-1, cx),
                "down" => self.point(1, cx),
                "tab" => {}
                _ => return,
            }
            return cx.stop_propagation();
        }
        if self.naming.is_some() || self.how || held.platform || held.control || held.alt {
            return;
        }
        if self.viewer.is_some() {
            match key {
                "left" => self.step(-1, cx),
                "right" => self.step(1, cx),
                "space" => self.toggle_player(cx),
                _ => return,
            }
            return cx.stop_propagation();
        }
        let far = if held.shift { 420. } else { 160. };
        match key {
            "left" => self.scene.slide(far, 0.),
            "right" => self.scene.slide(-far, 0.),
            "up" => self.scene.slide(0., far),
            "down" => self.scene.slide(0., -far),
            "=" | "+" | "-" | "_" => {
                let (win, k) = (self.scene.win, self.scene.view().k);
                self.scene.zoom_to(win.w / 2., win.h / 2., if matches!(key, "-" | "_") { k / 1.3 } else { k * 1.3 }, true);
            }
            _ => {
                let typed = event.keystroke.key_char.as_deref().filter(|typed| typed.chars().count() == 1 && !typed.chars().any(|c| c.is_whitespace() || c.is_control()));
                let Some(typed) = typed else { return };
                self.open_field(if typed == "/" { "" } else { typed }, window, cx);
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Focusable for Library {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Library {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = Theme::of(window.appearance());
        let size = window.viewport_size();
        self.scene.resize(Win { w: f64::from(f32::from(size.width)), h: f64::from(f32::from(size.height)) });
        // Everything that moves is moved on by the time since the window was last drawn.
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64();
        self.last_frame = now;
        let mut moving = self.scene.tick(dt);
        moving |= self.tick_viewer(dt);
        moving |= self.tick_lifts(dt);
        moving |= self.tick_mark(dt, cx);
        for gone in std::mem::take(&mut self.trash) {
            viewer::forget(gone, window, cx);
        }
        if moving {
            window.request_animation_frame();
        }
        // A folder that was just made is named as soon as it is on its board.
        if let Some(id) = self.name_next {
            if let Some(board) = self.scene.open().into_iter().find(|board| self.scene.find(*board, id).is_some()) {
                self.name_next = None;
                cx.defer_in(window, move |this, window, cx| this.start_naming(Naming::Card(board, id), window, cx));
            }
        }
        if !cx.has_active_drag() {
            self.dropping = None;
        }
        self.crumbs.borrow_mut().clear();
        // The pointer is followed wherever it is in the window, so a card that is being carried
        // keeps coming when it passes over the path or is let go outside the canvas.
        let me = cx.entity().downgrade();
        let pointer = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let on_move = me.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        on_move.update(cx, |this, cx| this.pointer_moved(event, window, cx)).ok();
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                        me.update(cx, |this, cx| this.pointer_up(false, window, cx)).ok();
                    }
                });
            },
        )
        .absolute()
        .size_0();
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        div()
            .id("library")
            .key_context("Library")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(th.paper)
            .text_color(th.ink)
            .text_size(px(13.))
            .line_height(px(18.))
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(|this, _: &AddFiles, _, cx| this.choose_files(cx)))
            .on_action(cx.listener(|this, _: &NewFolder, _, cx| this.new_folder(cx)))
            .on_action(cx.listener(|this, _: &Tidy, _, cx| this.tidy(cx)))
            .on_action(cx.listener(|this, _: &SeeAll, _, cx| {
                this.scene.see_all();
                cx.notify();
            }))
            .on_action(cx.listener(move |this, _: &ZoomIn, _, cx| {
                let k = this.scene.view().k;
                this.scene.zoom_to(f64::from(w) / 2., f64::from(h) / 2., k * 1.3, true);
                cx.notify();
            }))
            .on_action(cx.listener(move |this, _: &ZoomOut, _, cx| {
                let k = this.scene.view().k;
                this.scene.zoom_to(f64::from(w) / 2., f64::from(h) / 2., k / 1.3, true);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &GoUp, _, cx| this.go_up(cx)))
            .on_action(cx.listener(|this, _: &ShowDeleted, _, cx| this.show_deleted(cx)))
            .on_action(cx.listener(|this, _: &Ask, window, cx| match this.field.is_some() {
                true => this.close_field(window, cx),
                false => this.open_field("", window, cx),
            }))
            .on_action(cx.listener(|this, _: &ConnectAgent, _, cx| {
                this.how = true;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenInBrowser, _, cx| cx.open_url(&this.client.open_url())))
            .on_action(cx.listener(|this, _: &DeleteSelected, _, cx| {
                // The open file, or else whatever the pointer is over.
                let which = this.viewer.as_ref().map(|viewer| (viewer.board, viewer.item.id)).or(this.hover);
                if let Some((board, id)) = which.filter(|_| this.field.is_none() && this.naming.is_none()) {
                    this.delete(board, id, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &input::Confirm, window, cx| match this.field.is_some() {
                true => this.choose(None, window, cx),
                false => this.finish_naming(true, window, cx),
            }))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .child(self.stage(&th, cx))
            .children(self.path(&th, window, cx))
            .children(self.mark(&th, cx))
            .children(self.line(&th, cx))
            .children(self.viewer_layer(&th, cx))
            .children(self.toast_line(&th, cx))
            .children(self.field_layer(&th, cx))
            .children(self.how_layer(&th, cx))
            .children(self.ghost_layer(&th))
            .child(pointer)
    }
}

/// Used by the parts of the window that ask the relay for a file by its name in an address.
pub(crate) fn search_path(query: &str) -> String {
    format!("/api/search?q={}", encode(query))
}
