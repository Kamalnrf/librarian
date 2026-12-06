//! An open file. Its box grows from the card's cover to the middle of the window, over the canvas,
//! and goes back into it. What is known about the file is beside it.

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use gpui::{
    AnyElement, App, ClipboardItem, Context, FontWeight, Hsla, Image, ImageFormat, ListAlignment, ListHorizontalSizingBehavior, ListState, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit,
    PathBuilder, StyledImage, UniformListScrollHandle, WeakEntity, Window, canvas, div, img, list, point, prelude::*, px, relative, surface, uniform_list,
};
use librarian::ops::{bytes, stamp};
use librarian_canvas::{
    kinds::{Kind, ext, kind_of, word},
    layout::CW,
    mix,
    model::{Item, Version},
    spring::{self, Body, Step},
    view::{Frame, geometry},
};
use serde_json::json;

use super::{
    Library, Naming, as_is, button,
    chrome::kbd,
    draw::{self, Cover, Doc, How, Look, MONO},
    parse,
};
use crate::{player::Player, theme::Theme};

/// How much of a text file is read to show it.
const READ: u64 = 600_000;
/// The largest picture that is drawn from its own bytes. A larger one shows the relay's cover of it.
const FULL: u64 = 60_000_000;
/// How many pages of a PDF are held as pictures at once.
const PAGES: usize = 10;

static OPENED: AtomicU64 = AtomicU64::new(0);

pub struct Viewer {
    pub board: i64,
    pub item: Item,
    kind: Kind,
    /// How wide the file is for its height.
    ratio: f64,
    /// How far open it is: 0 is the card, 1 the middle of the window.
    p: Body<1>,
    /// The card's cover in the window, which it grows out of and goes back into. Without one it
    /// comes and goes where it is.
    from: Option<Frame>,
    closing: bool,
    /// Which opening this is, so what was asked for another file is known when it comes.
    n: u64,
    /// The file as text, once it has been read. Until then it is what its card shows.
    doc: Option<Arc<Doc>>,
    /// The file is longer than what was read of it.
    cut: bool,
    /// The widest line, which is as far as its lines scroll sideways.
    widest: usize,
    /// The picture itself, in place of the relay's smaller cover of it.
    full: Option<Arc<Image>>,
    /// The size of each page of a PDF.
    pages: Arc<Vec<(f32, f32)>>,
    page_pics: HashMap<usize, Arc<Image>>,
    page_asked: HashSet<usize>,
    versions: Vec<Version>,
    list: ListState,
    lines: UniformListScrollHandle,
    /// A video or a song, playing in the window.
    player: Option<Player>,
    /// Where the line to go anywhere in it is in the window, across: its left and its width.
    track: Rc<Cell<(f32, f32)>>,
}

fn on_screen(f: &Frame, w: f64, h: f64) -> bool {
    f.left + f.w > 0. && f.top + f.h > 0. && f.left < w && f.top < h
}

/// This computer's offset from UTC as `date` prints it, such as +0530.
#[cfg(not(windows))]
fn clock_offset() -> String {
    std::process::Command::new("date").arg("+%z").output().ok().and_then(|out| String::from_utf8(out.stdout).ok()).unwrap_or_default()
}

/// This computer's offset from UTC, such as +05:30, asked of PowerShell with no window shown.
#[cfg(windows)]
fn clock_offset() -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let read = std::process::Command::new("powershell").args(["-NoProfile", "-Command", "(Get-Date).ToString('zzz')"]).creation_flags(CREATE_NO_WINDOW).output();
    read.ok().and_then(|out| String::from_utf8(out.stdout).ok()).unwrap_or_default()
}

/// How far east of Greenwich this computer's clock is, in seconds.
fn zone() -> i64 {
    static ZONE: OnceLock<i64> = OnceLock::new();
    *ZONE.get_or_init(|| {
        let read = clock_offset();
        // Windows writes it as +05:30.
        let read = read.trim().replace(':', "");
        let (Some(sign), Some(hours), Some(minutes)) = (read.get(..1), read.get(1..3).and_then(|h| h.parse::<i64>().ok()), read.get(3..5).and_then(|m| m.parse::<i64>().ok())) else { return 0 };
        (hours * 3600 + minutes * 60) * if sign == "-" { -1 } else { 1 }
    })
}

/// When something was done, as you would say it today.
fn when(t: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (then, today, yesterday) = (stamp(t + zone()), stamp(now + zone()), stamp(now + zone() - 86_400));
    if then[..10] == today[..10] {
        return format!("today {}", &then[11..16]);
    }
    if then[..10] == yesterday[..10] {
        return "yesterday".into();
    }
    let month = then[5..7].parse::<usize>().ok().and_then(|m| MONTHS.get(m.wrapping_sub(1))).copied().unwrap_or_default();
    let day = then[8..10].trim_start_matches('0');
    if then[..4] == today[..4] { format!("{day} {month}") } else { format!("{day} {month} {}", &then[..4]) }
}

/// Who did something. An agent is said to be one, unless its name already says so.
fn by(author: &str, agent: bool) -> String {
    match agent && !author.to_lowercase().contains("agent") {
        true => format!("{author} (agent)"),
        false => author.to_string(),
    }
}

/// The end of a path, which says the most about it, in at most `most` characters.
fn tail(path: &str, most: usize) -> String {
    let n = path.chars().count();
    if n <= most {
        return path.to_string();
    }
    format!("…{}", path.chars().skip(n - most + 1).collect::<String>())
}

/// A moment in a video or a song, as a player shows it: 0:42, or 1:02:03.
fn clock(seconds: f64) -> String {
    let s = seconds.max(0.) as u64;
    match s >= 3600 {
        true => format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60),
        false => format!("{}:{:02}", s / 60, s % 60),
    }
}

/// Rounds the corners of a video, which is drawn square, by drawing what is around its box over
/// them.
fn corners(radius: f32, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let r = px(radius);
            let (x0, y0, x1, y1) = (bounds.left(), bounds.top(), bounds.right(), bounds.bottom());
            for (corner, a, b) in [
                (point(x0, y0), point(x0 + r, y0), point(x0, y0 + r)),
                (point(x1, y0), point(x1, y0 + r), point(x1 - r, y0)),
                (point(x1, y1), point(x1 - r, y1), point(x1, y1 - r)),
                (point(x0, y1), point(x0, y1 - r), point(x0 + r, y1)),
            ] {
                // A quarter circle as one curve, its control points this far toward the corner.
                let toward = |from: gpui::Point<gpui::Pixels>| point(from.x + (corner.x - from.x) * 0.5523, from.y + (corner.y - from.y) * 0.5523);
                let mut path = PathBuilder::fill();
                path.move_to(corner);
                path.line_to(a);
                path.cubic_bezier_to(b, toward(a), toward(b));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .absolute()
    .left_0()
    .top_0()
    .size_full()
}

/// Lets go of a picture that will not be drawn again: what was read of it, and what was drawn.
pub(super) fn forget(image: Arc<Image>, window: &mut Window, cx: &mut App) {
    if let Some(drawn) = image.clone().get_render_image(window, cx) {
        cx.drop_image(drawn, Some(window));
    }
    image.remove_asset(cx);
}

/// The open file, when it is still the opening that something was asked for.
fn mine(library: &mut Library, n: u64) -> Option<&mut Viewer> {
    library.viewer.as_mut().filter(|viewer| viewer.n == n)
}

fn cache() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("Librarian/open")
}

impl Viewer {
    fn set_doc(&mut self, doc: Doc, cut: bool) {
        self.cut = cut;
        let more = usize::from(cut);
        match &doc {
            Doc::Md(blocks) => self.list.reset(blocks.len() + more),
            Doc::Text(lines) => self.list.reset(lines.len() + more),
            Doc::Code(lines) => self.widest = lines.iter().enumerate().max_by_key(|(_, line)| line.text.len()).map_or(0, |(n, _)| n),
            Doc::Table { .. } => {}
        }
        self.doc = Some(Arc::new(doc));
    }

    /// The pictures it holds, to be let go of.
    fn pictures(&mut self) -> Vec<Arc<Image>> {
        self.full.take().into_iter().chain(self.page_pics.drain().map(|(_, pic)| pic)).collect()
    }
}

impl Library {
    /// Opens a file out of its card. With a file already open, that one changes in place.
    pub(super) fn open_viewer(&mut self, board: i64, id: i64, cx: &mut Context<Self>) {
        let Some(item) = self.scene.find(board, id).filter(|it| !it.is_folder()).cloned() else { return };
        let win = self.scene.win;
        let was = self.viewer.take();
        let stepping = was.as_ref().is_some_and(|was| !was.closing);
        // Opened again while it is still closing, it turns around from where it is.
        let turning = was.as_ref().is_some_and(|was| was.closing && was.board == board && was.item.id == id);
        let mut p = match was {
            Some(mut was) => {
                self.trash.extend(was.pictures());
                if turning { was.p } else { Body::new([if stepping { 1. } else { 0. }], spring::OPEN).fine(0, 0.0004) }
            }
            None => Body::new([0.], spring::OPEN).fine(0, 0.0004),
        };
        p.aim(&[(0, 1.)]);
        let kind = kind_of(&item);
        let from = self.scene.cover_frame(board, id).filter(|from| !stepping && on_screen(from, win.w, win.h));
        let doc = item.head.and_then(|head| self.docs.get(&head)).cloned();
        let count = match doc.as_deref() {
            Some(Doc::Md(blocks)) => blocks.len(),
            Some(Doc::Text(lines)) => lines.len(),
            _ => 1,
        };
        self.scene.opened = Some((board, id));
        self.saw(&item);
        self.viewer = Some(Viewer {
            board,
            kind,
            ratio: self.scene.shape(&item),
            item,
            p,
            from,
            closing: false,
            n: OPENED.fetch_add(1, Ordering::Relaxed) + 1,
            doc,
            cut: false,
            widest: 0,
            full: None,
            pages: Arc::default(),
            page_pics: HashMap::new(),
            page_asked: HashSet::new(),
            versions: vec![],
            list: ListState::new(count, ListAlignment::Top, px(600.)),
            lines: UniformListScrollHandle::new(),
            player: None,
            track: Rc::default(),
        });
        self.read_history(cx);
        self.fill(cx);
        cx.notify();
    }

    pub(super) fn close_viewer(&mut self, cx: &mut Context<Self>) {
        let win = self.scene.win;
        let Some(viewer) = self.viewer.as_mut().filter(|viewer| !viewer.closing) else { return };
        viewer.closing = true;
        // It stops at once, and its cover goes back into the card.
        viewer.player = None;
        viewer.from = self.scene.cover_frame(viewer.board, viewer.item.id).filter(|from| on_screen(from, win.w, win.h));
        viewer.p.aim(&[(0, 0.)]);
        if matches!(self.naming, Some(Naming::Title(_))) {
            self.naming = None;
        }
        cx.notify();
    }

    /// Moves the open file on by `dt` seconds. Returns whether it is still moving.
    pub(super) fn tick_viewer(&mut self, dt: f64) -> bool {
        let motion = self.scene.motion;
        let Some(viewer) = &mut self.viewer else { return false };
        let step = viewer.p.step(dt, motion);
        if viewer.closing && !viewer.p.live() {
            self.trash.extend(viewer.pictures());
            self.viewer = None;
            self.scene.opened = None;
            return false;
        }
        let playing = viewer.player.as_mut().is_some_and(Player::pull);
        step == Step::Moving || playing
    }

    pub(super) fn toggle_player(&mut self, cx: &mut Context<Self>) {
        if let Some(player) = self.viewer.as_mut().and_then(|viewer| viewer.player.as_mut()) {
            player.toggle();
            cx.notify();
        }
    }

    /// Goes to the moment under the pointer on the line along the bottom of a video.
    fn scrub(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(viewer) = self.viewer.as_mut() else { return };
        let (left, width) = viewer.track.get();
        let Some(player) = viewer.player.as_mut() else { return };
        if let (_, Some(long)) = player.time() {
            player.seek(f64::from(((x - left) / width.max(1.)).clamp(0., 1.)) * long);
            cx.notify();
        }
    }

    /// The library was read again: the open file may have a new name or a new version, or be gone.
    pub(super) fn viewer_follows(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = self.viewer.as_mut().filter(|viewer| !viewer.closing) else { return };
        let Some(now) = self.scene.find(viewer.board, viewer.item.id).cloned() else { return self.close_viewer(cx) };
        let changed = now.head != viewer.item.head;
        viewer.item = now;
        if changed {
            viewer.n = OPENED.fetch_add(1, Ordering::Relaxed) + 1;
            viewer.page_asked.clear();
            let old = viewer.pictures();
            self.trash.extend(old);
        }
        self.read_history(cx);
        if changed {
            self.fill(cx);
        }
    }

    /// Reads who made each version of the open file, and when.
    fn read_history(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = &self.viewer else { return };
        let (n, id) = (viewer.n, viewer.item.id);
        self.call(
            cx,
            move |client| client.get(&format!("/api/history/{id}")).and_then(parse::<Vec<Version>>),
            move |this, reply, _| {
                if let (Some(viewer), Ok(versions)) = (mine(this, n), reply) {
                    viewer.versions = versions;
                }
            },
        );
    }

    /// Reads what the open file shows at its full size.
    fn fill(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = &self.viewer else { return };
        let (n, id, head, kind) = (viewer.n, viewer.item.id, viewer.item.head, viewer.kind);
        let (name, size, mime) = (viewer.item.name.clone(), viewer.item.size, viewer.item.mime.clone());
        match kind {
            Kind::Md | Kind::Table | Kind::Code | Kind::Text => self.call(
                cx,
                move |client| client.start_of(id, head, READ).map(|read| Doc::read(kind, &name, &String::from_utf8_lossy(&read))),
                move |this, reply, cx| match reply {
                    Ok(doc) => drop(mine(this, n).map(|viewer| viewer.set_doc(doc, size > READ))),
                    Err(e) if mine(this, n).is_some() => this.say(format!("The rest of this file could not be read. {e}"), None, cx),
                    Err(_) => {}
                },
            ),
            Kind::Pdf => self.call(
                cx,
                move |client| client.get(&format!("/api/pages/{id}")).and_then(|reply| parse::<Vec<(f32, f32)>>(reply["pages"].clone())),
                move |this, reply, _| {
                    if let (Some(viewer), Ok(pages)) = (mine(this, n), reply) {
                        viewer.list.reset(pages.len().max(1));
                        viewer.pages = Arc::new(pages);
                    }
                },
            ),
            Kind::Image => {
                let Some(format) = as_is(&mime).filter(|_| size <= FULL) else { return };
                let version = head.map(|head| format!("?version={head}")).unwrap_or_default();
                self.call(
                    cx,
                    move |client| client.bytes(&format!("/api/file/{id}{version}")),
                    move |this, reply, _| {
                        if let (Some(viewer), Ok(read)) = (mine(this, n), reply) {
                            viewer.full = Some(Arc::new(Image::from_bytes(format, read)));
                        }
                    },
                );
            }
            // It streams from the relay, so a long video starts at once.
            Kind::Video | Kind::Audio => {
                let version = head.map(|head| format!("?version={head}")).unwrap_or_default();
                let player = Player::play(&format!("{}/api/file/{id}{version}", self.client.base), &self.client.authorization(), kind == Kind::Video);
                if let Some(viewer) = self.viewer.as_mut() {
                    viewer.player = player;
                }
            }
            _ => {}
        }
    }

    /// Asks for the picture of a page that is about to be seen. Only the pages near it are kept.
    fn want_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let Some(viewer) = self.viewer.as_mut().filter(|viewer| viewer.kind == Kind::Pdf && !viewer.pages.is_empty()) else { return };
        if !viewer.page_asked.insert(page) {
            return;
        }
        let (n, id, head) = (viewer.n, viewer.item.id, viewer.item.head.unwrap_or_default());
        self.call(
            cx,
            move |client| client.bytes(&format!("/api/page/{id}/{page}?v={head}")),
            move |this, reply, _| {
                let Some(viewer) = this.viewer.as_mut().filter(|viewer| viewer.n == n) else { return };
                let Ok(read) = reply else { return };
                viewer.page_pics.insert(page, Arc::new(Image::from_bytes(ImageFormat::Jpeg, read)));
                let mut held: Vec<usize> = viewer.page_pics.keys().copied().collect();
                held.sort_by_key(|other| other.abs_diff(page));
                for far in held.into_iter().skip(PAGES) {
                    viewer.page_asked.remove(&far);
                    this.trash.extend(viewer.page_pics.remove(&far));
                }
            },
        );
    }

    /// The file before or after the open one on its board.
    pub(super) fn step(&mut self, by: i32, cx: &mut Context<Self>) {
        let Some(viewer) = self.viewer.as_ref().filter(|viewer| !viewer.closing) else { return };
        let board = viewer.board;
        let files: Vec<i64> = self.scene.items(board).into_iter().filter(|it| !it.is_folder()).map(|it| it.id).collect();
        let next = files.iter().position(|id| *id == viewer.item.id).and_then(|at| usize::try_from(at as i64 + i64::from(by)).ok()).and_then(|at| files.get(at));
        if let Some(next) = next {
            self.open_viewer(board, *next, cx);
        }
    }

    /// Opens the file in whatever this computer opens such files with.
    fn open_outside(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = &self.viewer else { return };
        let (id, head, name) = (viewer.item.id, viewer.item.head, viewer.item.name.clone());
        self.call(
            cx,
            move |client| {
                let folder = cache().join(head.unwrap_or(id).to_string());
                let file = folder.join(&name);
                let failed = |e: std::io::Error| format!("{}: {e}", file.display());
                if !file.is_file() {
                    std::fs::create_dir_all(&folder).map_err(failed)?;
                    // Under another name until all of it is here.
                    let part = folder.join(".part");
                    client.download(id, head, &mut std::fs::File::create(&part).map_err(failed)?)?;
                    std::fs::rename(&part, &file).map_err(failed)?;
                }
                // Explorer opens a file in its app the way a double-click does.
                let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
                std::process::Command::new(opener).arg(&file).status().map_err(|e| format!("Could not run {opener}: {e}"))?;
                Ok(())
            },
            |this, reply, cx| {
                if let Err(e) = reply {
                    this.say(e, None, cx);
                }
            },
        );
    }

    fn save_copy(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = &self.viewer else { return };
        let (id, head, name) = (viewer.item.id, viewer.item.head, viewer.item.name.clone());
        let downloads = dirs::download_dir().unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&downloads, Some(&name));
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else { return };
            let to = path.clone();
            let saved = cx
                .background_spawn(async move {
                    let mut file = std::fs::File::create(&to).map_err(|e| format!("{}: {e}", to.display()))?;
                    client.download(id, head, &mut file)
                })
                .await;
            let said = match saved {
                Ok(_) => format!("Saved to {}.", path.display()),
                Err(e) => e,
            };
            this.update(cx, |this, cx| this.say(said, None, cx)).ok();
        })
        .detach();
    }

    /// The file at its full size.
    fn page(&self, viewer: &Viewer, w: f32, h: f32, th: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let it = &viewer.item;
        let cover = it.head.and_then(|head| self.covers.get(&head)).and_then(|cover| if let Cover::Ready(image) = cover { Some(image.clone()) } else { None });
        let outside = |id: &'static str, says: &'static str, cx: &mut Context<Self>| {
            button(id).px(px(14.)).py(px(5.)).rounded_full().bg(th.ink).text_color(th.paper).font_weight(FontWeight::MEDIUM).child(says).on_click(cx.listener(|this, _, _, cx| this.open_outside(cx)))
        };
        let slab = |below: AnyElement| {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(14.))
                .text_color(th.dim)
                .child(div().text_size(px(40.)).line_height(px(44.)).font_weight(FontWeight::SEMIBOLD).text_color(th.ink).child(ext(&it.name).to_uppercase()))
                .child(bytes(it.size))
                .child(below)
                .into_any_element()
        };
        let th = *th;
        match (viewer.kind, viewer.doc.clone()) {
            (Kind::Image, _) => match viewer.full.clone().or(cover) {
                Some(image) => img(image).size_full().object_fit(ObjectFit::Contain).rounded(px(12.)).into_any_element(),
                None => div().into_any_element(),
            },
            (Kind::Video, _) => {
                // Its frames are drawn once the box has grown, because video cannot fade or have
                // round corners. Until then, and when it cannot play here, its cover is shown.
                let settled = !viewer.closing && viewer.p.x(0) > 0.98;
                let film = viewer.player.as_ref().and_then(|player| player.frame.clone()).filter(|_| settled);
                let showing = film.is_some();
                let over = match self.controls(viewer, true, cx) {
                    Some(bar) => div().absolute().left(px(16.)).right(px(16.)).bottom(px(16.)).child(bar),
                    None => div().absolute().left_0().top_0().size_full().flex().items_center().justify_center().child(outside("outside", "Open", cx)),
                };
                div()
                    .id("film")
                    .group("film")
                    .size_full()
                    .relative()
                    .bg(gpui::black())
                    .children(cover.map(|image| img(image).size_full().object_fit(ObjectFit::Contain)))
                    .children(film.map(|frame| surface(frame).absolute().left_0().top_0().size_full()))
                    .when(showing, |film| film.child(corners(12., th.veil)))
                    .child(over)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_player(cx)))
                    .into_any_element()
            }
            (Kind::Audio, _) => match self.controls(viewer, false, cx) {
                Some(bar) => slab(div().mt(px(6.)).w(px(360.)).child(bar).into_any_element()),
                None => slab(outside("outside", "Open", cx).into_any_element()),
            },
            (Kind::Pdf, _) => {
                let (pages, pics, first) = (viewer.pages.clone(), viewer.page_pics.clone(), cover);
                let ratio = viewer.ratio as f32;
                let me: WeakEntity<Self> = cx.entity().downgrade();
                let wide = w - 36.;
                let pdf = list(viewer.list.clone(), move |n, _, cx| {
                    let tall = pages.get(n).map_or(wide / ratio, |(pw, ph)| wide * ph / pw.max(1.));
                    if !pages.is_empty() && !pics.contains_key(&n) {
                        me.update(cx, |this, cx| this.want_page(n, cx)).ok();
                    }
                    // Until a page's picture is here, the first shows the cover and the rest are blank.
                    let pic = pics.get(&n).cloned().or_else(|| first.clone().filter(|_| n == 0));
                    let last = n + 1 >= pages.len().max(1);
                    let sheet = div().w(px(wide)).h(px(tall)).bg(gpui::white()).shadow(th.pop()).children(pic.map(|pic| img(pic).size_full().object_fit(ObjectFit::Fill)));
                    div().px(px(18.)).pt(px(if n == 0 { 18. } else { 14. })).pb(px(if last { 18. } else { 0. })).child(sheet).into_any_element()
                });
                div().size_full().bg(th.paper).child(div().size_full().bg(th.tint2).child(pdf.size_full())).into_any_element()
            }
            (Kind::Md, Some(doc)) if matches!(*doc, Doc::Md(_)) => {
                // A page of running text is at most this wide, in the middle of its box.
                let pad = ((w * 0.08).clamp(20., 72.), (w * 0.06).clamp(24., 64.));
                let wide = (w - 2. * pad.0).min(620.);
                let cut = viewer.cut;
                let md = list(viewer.list.clone(), move |n, _, _| {
                    let Doc::Md(blocks) = &*doc else { return div().into_any_element() };
                    let last = n + 1 >= blocks.len() + usize::from(cut);
                    let row = div().px(px(pad.0)).pt(px(if n == 0 { pad.1 } else { 0. })).pb(px(if last { pad.1 } else { 0. })).flex().justify_center();
                    match blocks.get(n) {
                        // Each block's links are told apart by where the block is.
                        Some(block) => row.child(div().w(px(wide)).child(draw::block(block, n == 0, 15., &th, Some(&Cell::new(n * 1000))))).into_any_element(),
                        None => row.child(div().w(px(wide)).text_size(px(12.)).text_color(th.dim).child("The rest of this file is not shown.")).into_any_element(),
                    }
                });
                div().size_full().text_size(px(15.)).line_height(px(24.75)).text_color(th.ink).child(md.size_full()).into_any_element()
            }
            (Kind::Text, Some(doc)) if matches!(*doc, Doc::Text(_)) => {
                let pad = ((w * 0.08).clamp(20., 72.), (w * 0.06).clamp(24., 64.));
                let cut = viewer.cut;
                let text = list(viewer.list.clone(), move |n, _, _| {
                    let Doc::Text(lines) = &*doc else { return div().into_any_element() };
                    let last = n + 1 >= lines.len() + usize::from(cut);
                    let row = div().px(px(pad.0)).pt(px(if n == 0 { pad.1 } else { 0. })).pb(px(if last { pad.1 } else { 0. })).min_h(px(20.8));
                    match lines.get(n) {
                        Some(line) => row.child(line.text.clone()).into_any_element(),
                        None => row.text_color(th.dim).child("The rest of this file is not shown.").into_any_element(),
                    }
                });
                div().size_full().font_family(MONO).text_size(px(13.)).line_height(px(20.8)).text_color(th.ink).child(text.size_full()).into_any_element()
            }
            (Kind::Code, Some(doc)) if matches!(*doc, Doc::Code(_)) => {
                let Doc::Code(lines) = &*doc else { return div().into_any_element() };
                let (count, cut) = (lines.len(), viewer.cut);
                // The numbers are as wide as the largest of them.
                let gutter = count.to_string().len() as f32 * 12.5 * 0.602 + 18.;
                let doc = doc.clone();
                let code = uniform_list("code", count + usize::from(cut), move |range, _, _| {
                    let Doc::Code(lines) = &*doc else { return vec![] };
                    range
                        .map(|n| {
                            let row = div().h(px(20.)).pl(px(22.)).pr(px(22.)).flex().whitespace_nowrap();
                            match lines.get(n) {
                                Some(line) => row.child(div().flex_none().w(px(gutter)).pr(px(18.)).text_right().text_color(th.faint).child((n + 1).to_string())).child(draw::code_line(line, &th)),
                                None => row.text_color(th.dim).child("The rest of this file is not shown."),
                            }
                        })
                        .collect()
                })
                .track_scroll(viewer.lines.clone())
                .with_width_from_item(Some(viewer.widest))
                .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained);
                div().size_full().py(px(20.)).font_family(MONO).text_size(px(12.5)).line_height(px(20.)).text_color(th.ink).child(code.size_full()).into_any_element()
            }
            (Kind::Table, Some(doc)) if matches!(*doc, Doc::Table { .. }) => {
                let Doc::Table { rows, numeric, chars, more } = &*doc else { return div().into_any_element() };
                let widths = draw::column_widths(chars, 12.);
                let (numeric, count, more) = (numeric.clone(), rows.len().saturating_sub(1), *more || viewer.cut);
                let head = rows.first().map(|head| draw::table_row(head, &widths, &numeric, true, Some(None), 12., &th));
                // The names of the columns stay at the top, and move sideways with the rows.
                let across = viewer.lines.0.borrow().base_handle.offset().x;
                let doc = doc.clone();
                let body = uniform_list("rows", count + usize::from(more), move |range, _, _| {
                    let Doc::Table { rows, .. } = &*doc else { return vec![] };
                    range
                        .map(|n| match rows.get(n + 1) {
                            Some(row) => div().px(px(22.)).flex().child(draw::table_row(row, &widths, &numeric, false, Some(Some(n + 1)), 12., &th)),
                            None => div().px(px(22.)).py(px(5.)).text_color(th.dim).child("The rest of this file is not shown."),
                        })
                        .collect()
                })
                .track_scroll(viewer.lines.clone())
                .with_width_from_item(Some(0))
                .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained);
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .font_family(MONO)
                    .text_size(px(12.))
                    .line_height(px(16.8))
                    .text_color(th.ink)
                    .child(div().flex_none().w_full().overflow_hidden().pt(px(13.)).child(div().relative().left(across).px(px(22.)).flex().children(head)))
                    .child(div().flex_1().min_h_0().pb(px(12.)).child(body.size_full()))
                    .into_any_element()
            }
            // A text file that has not been read yet shows nothing for a moment.
            (Kind::Md | Kind::Table | Kind::Code | Kind::Text, _) => div().into_any_element(),
            _ => {
                let _ = h;
                slab(outside("outside", "Open", cx).into_any_element())
            }
        }
    }

    /// Play or pause, where it is, and a line to go anywhere in it. Over a video that is playing,
    /// they show while the pointer is on it.
    fn controls(&self, viewer: &Viewer, over: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let player = viewer.player.as_ref().filter(|player| !player.failed())?;
        let (at, long) = player.time();
        let done = long.map_or(0., |long| (at / long.max(0.001)).clamp(0., 1.)) as f32;
        let playing = player.playing();
        let white = gpui::white();
        let glyph = match playing {
            true => div().flex().gap(px(3.)).child(div().w(px(3.)).h(px(11.)).rounded(px(1.)).bg(white)).child(div().w(px(3.)).h(px(11.)).rounded(px(1.)).bg(white)),
            false => div().text_size(px(11.)).child("▶"),
        };
        let track = viewer.track.clone();
        let line = div()
            .flex_1()
            .h(px(22.))
            .relative()
            .flex()
            .items_center()
            .child(canvas(move |bounds, _, _| track.set((f32::from(bounds.left()), f32::from(bounds.size.width))), |_, _, _, _| {}).absolute().left_0().top_0().size_full())
            .child(div().w_full().h(px(3.)).rounded_full().bg(white.opacity(0.3)).child(div().h_full().w(relative(done)).rounded_full().bg(white)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.scrub(f32::from(event.position.x), cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.scrub(f32::from(event.position.x), cx);
                }
            }));
        let bar = div()
            .h(px(34.))
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded_full()
            .bg(gpui::black().opacity(0.55))
            .text_color(white)
            .text_size(px(12.))
            .font_family(MONO)
            .child(button("toggle").w(px(14.)).h(px(22.)).flex().items_center().justify_center().child(glyph).on_click(cx.listener(|this, _, _, cx| this.toggle_player(cx))))
            .child(clock(at))
            .child(line)
            .child(long.map_or_else(|| "–:––".to_string(), clock))
            // A press on them is theirs, not the video's, which plays or pauses on a click.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        Some(match over && playing {
            true => bar.opacity(0.).group_hover("film", |bar| bar.opacity(1.)).into_any_element(),
            false => bar.into_any_element(),
        })
    }

    /// What is known about the open file, beside it.
    fn info(&self, viewer: &Viewer, th: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let it = &viewer.item;
        let (board, id) = (viewer.board, it.id);
        let path = self.scene.path_of(board, it);
        let folder = match path.rsplit_once('/') {
            Some((folder, _)) if !folder.is_empty() => folder.to_string(),
            _ => "/".to_string(),
        };
        let title = match self.naming == Some(Naming::Title(id)) {
            true => div().flex_1().min_w_0().mx(px(-5.)).px(px(5.)).py(px(2.)).rounded(px(5.)).bg(th.page).shadow(th.ring()).child(self.rename.clone()).into_any_element(),
            false => button("title")
                .flex_1()
                .min_w_0()
                .mx(px(-5.))
                .px(px(5.))
                .py(px(2.))
                .rounded(px(5.))
                .truncate()
                .cursor(gpui::CursorStyle::IBeam)
                .hover(|title| title.bg(th.tint))
                .child(it.name.clone())
                .on_click(cx.listener(move |this, _, window, cx| this.start_naming(Naming::Title(id), window, cx)))
                .into_any_element(),
        };
        let shut = button("shut")
            .flex_none()
            .size(px(28.))
            .mr(px(-6.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .text_size(px(13.))
            .text_color(th.dim)
            .hover(|shut| shut.bg(th.tint).text_color(th.ink))
            .child("✕")
            .on_click(cx.listener(|this, _, _, cx| this.close_viewer(cx)));
        let bar = div().flex().items_center().gap(px(8.)).text_size(px(17.)).line_height(px(22.)).font_weight(FontWeight::SEMIBOLD).text_color(th.ink).child(title).child(shut);

        let mut facts = vec![("Kind", word(it)), ("Size", bytes(it.size)), ("Added", when(it.mtime)), ("By", it.author.as_deref().map(|author| by(author, it.agent)).filter(|who| !who.is_empty()).unwrap_or_else(|| "you".into())), ("In", folder)];
        if !viewer.pages.is_empty() {
            facts.push(("Pages", viewer.pages.len().to_string()));
        }
        let facts = div().mt(px(12.)).mb(px(14.)).flex().flex_col().gap(px(4.)).children(facts.into_iter().map(|(name, value)| div().flex().gap(px(16.)).child(div().flex_none().w(px(44.)).text_color(th.dim).child(name)).child(div().flex_1().min_w_0().truncate().child(value))));

        let copied = path.clone();
        let copy = button("copy")
            .mx(px(-8.))
            .px(px(8.))
            .py(px(4.))
            .min_h(px(32.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .bg(th.tint)
            .hover(|copy| copy.bg(th.tint2))
            .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().font_family(MONO).text_size(px(12.)).child(tail(&path, 22)))
            .child(div().flex_none().text_color(th.dim).child("Copy path"))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                this.say(format!("Copied {copied}. An agent reads it with: librarian read \"{copied}\""), None, cx);
            }));

        let act = |id: &'static str, says: &'static str| button(id).text_color(th.accent).child(says);
        let acts = div()
            .mt(px(12.))
            .flex()
            .flex_wrap()
            .gap_x(px(16.))
            .gap_y(px(4.))
            .child(act("open", "Open").on_click(cx.listener(|this, _, _, cx| this.open_outside(cx))))
            .child(act("save", "Save a copy…").on_click(cx.listener(|this, _, _, cx| this.save_copy(cx))))
            .child(act("delete", "Delete").text_color(th.bad).on_click(cx.listener(move |this, _, _, cx| this.delete(board, id, cx))));

        let history = viewer.versions.iter().enumerate().map(|(n, version)| {
            let said = format!("{} · {} · {}{}", when(version.created), by(&version.author, version.agent), bytes(version.size), if version.current { " · current" } else { "" });
            let back = (!version.current).then(|| {
                let version = version.id;
                button(("back", n)).flex_none().text_color(th.accent).child("Restore").on_click(cx.listener(move |this, _, _, cx| {
                    this.act(cx, Some("That version is current again, saved as a new version.".into()), None, move |client| client.post("/api/restore", &json!({ "id": id, "version": version })));
                }))
            });
            div().py(px(3.)).flex().items_start().gap(px(10.)).child(div().flex_1().min_w_0().child(said)).children(back)
        });
        let history = div().id("history").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().children(history);

        let files: Vec<i64> = self.scene.items(board).into_iter().filter(|it| !it.is_folder()).map(|it| it.id).collect();
        let at = files.iter().position(|other| *other == id).map_or(0, |at| at + 1);
        let turn = |id: &'static str, key: &'static str, by: i32, cx: &mut Context<Self>| button(id).py(px(6.)).px(px(2.)).child(kbd(key, th)).on_click(cx.listener(move |this, _, _, cx| this.step(by, cx)));
        let steps = div().pt(px(14.)).flex().items_center().justify_between().text_color(th.dim).child(turn("before", "←", -1, cx)).child(format!("{at} of {}", files.len())).child(turn("after", "→", 1, cx));

        vec![
            bar.into_any_element(),
            facts.into_any_element(),
            copy.into_any_element(),
            acts.into_any_element(),
            div().mt(px(20.)).mb(px(5.)).text_color(th.dim).child("History").into_any_element(),
            history.into_any_element(),
            steps.into_any_element(),
        ]
    }

    pub(super) fn viewer_layer(&self, th: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let viewer = self.viewer.as_ref()?;
        let (g, beside) = geometry(viewer.kind, viewer.ratio, self.scene.win);
        let p = viewer.p.x(0);
        let q = p.clamp(0., 1.) as f32;
        let r = match viewer.from {
            Some(f) => Frame { left: mix(f.left, g.left, p), top: mix(f.top, g.top, p), w: mix(f.w, g.w, p).max(1.), h: mix(f.h, g.h, p).max(1.) },
            None => g,
        };
        let veil = div().absolute().left_0().top_0().size_full().bg(th.veil).opacity(q).when(!viewer.closing, |veil| veil.occlude().on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close_viewer(cx))));

        // A picture grows with its box. Anything else is drawn once at its full size, and the box
        // shows more of it as it grows, under the card's own picture of it, which fades.
        let picture = viewer.kind == Kind::Image;
        let (w, h) = if picture { (r.w as f32, r.h as f32) } else { (g.w as f32, g.h as f32) };
        let page = div().absolute().left_0().top_0().w(px(w)).h(px(h)).when(!picture && viewer.from.is_some(), |page| page.opacity(((q - 0.3) / 0.4).clamp(0., 1.))).child(self.page(viewer, w, h, th, cx));
        let fading = if picture || viewer.from.is_none() { 0. } else { (1. - (q - 0.1) / 0.5).clamp(0., 1.) };
        let poster = (fading > 0.).then(|| {
            let look = Look { th, covers: &self.covers, docs: &self.docs };
            let k = (r.w / CW) as f32;
            let card = self.scene.shape(&viewer.item) as f32;
            div().absolute().left_0().top_0().opacity(fading).child(draw::cover(&viewer.item, viewer.kind, r.w as f32, r.w as f32 / card, k, &[], &look, How::default()))
        });
        let stage = div()
            .absolute()
            .left(px(r.left as f32))
            .top(px(r.top as f32))
            .w(px(r.w as f32))
            .h(px(r.h as f32))
            .rounded(px(12.))
            .bg(th.page)
            .shadow(th.deep())
            .overflow_hidden()
            .occlude()
            .when(viewer.from.is_none(), |stage| stage.opacity(q))
            .child(page)
            .children(poster);

        // What is known about the file stays at the edge of the box.
        let aside = div()
            .absolute()
            .left(px((beside.left + r.left + r.w - g.left - g.w) as f32))
            .top(px(beside.top as f32))
            .w(px(beside.w as f32))
            .h(px(beside.h as f32))
            .pl(px(26.))
            .pr(px(10.))
            .py(px(2.))
            .flex()
            .flex_col()
            .text_color(th.text)
            .opacity((((p - 0.5) / 0.5) as f32).clamp(0., 1.))
            .occlude()
            .children(self.info(viewer, th, cx));
        Some(div().absolute().left_0().top_0().size_full().child(veil).child(stage).child(aside).into_any_element())
    }
}
