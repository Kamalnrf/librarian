//! The canvas, with no window. A board is one folder's canvas, and there is one canvas. The
//! library's fills the window. A folder opens where its card is, on the board that card is on, and
//! that board makes room for it. So a folder in a folder in a folder is still on the same canvas,
//! however deep, and is reached the way everything else is: by moving over it.
//!
//! A window gives this the pointer and the time, asks what to draw, and sends what was changed to
//! the relay.

use std::collections::{HashMap, HashSet};

use crate::{
    kinds::{Kind, kind_of},
    layout::{CAP, CW, GAP, Kept, Layout, Mode, Rect, Thing, Win, clear_spot, fit, spots, tall},
    mix,
    model::{Folder, Item},
    room::{Open, PAD, cuts, pushed, reach, room_for, unpush},
    round,
    spring::{self, Body, Step},
    view::{self, Frame, View},
};

pub const ROOT: i64 = 1;
/// The key the columns of the deleted things are remembered under.
const DELETED: i64 = -1;
/// What a card's body holds: where it is on its board, how tall its cover is, its size and how
/// solid it is.
const X: usize = 0;
const Y: usize = 1;
const H: usize = 2;
const S: usize = 3;
const O: usize = 4;
/// How long a card rests on another file before the two are offered as a folder, in seconds.
const DWELL: f64 = 0.52;

struct Card {
    body: Body<5>,
    pushed: (f64, f64),
    /// On its way out, drawn from what it last was.
    gone: Option<Item>,
}

pub struct Board {
    pub id: i64,
    pub data: Folder,
    pub layout: Layout,
    cards: HashMap<i64, Card>,
    /// The order cards are drawn in. The last is on top.
    order: Vec<i64>,
    /// How the folders on this board lay out what is in them, to draw it small on their cards.
    minis: HashMap<i64, Layout>,
    fresh: bool,
}

/// A folder that is open on a board, or still closing.
struct Layer {
    id: i64,
    under: i64,
    /// The height of the cover it opened from.
    ph: f64,
    w: f64,
    h: f64,
    /// How far open it is, from 0 to 1.
    p: Body<1>,
    /// What is left of a change in what it holds: x, y, width, height.
    d: Body<4>,
    closing: bool,
    live: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Target {
    Card { board: i64, id: i64 },
    Crumb(i64),
}

struct Over {
    target: Target,
    name: String,
    folder: bool,
    frame: Frame,
    armed: bool,
    since: f64,
}

struct Drag {
    id: i64,
    board: i64,
    item: Item,
    /// How large the card was drawn where it was picked up.
    kk: f64,
    grab: (f64, f64),
    at: (f64, f64),
    rest: (f64, f64),
    over: Option<Over>,
}

/// The copy of a card that follows the pointer: where it is, its size and how solid it is.
struct Ghost {
    item: Item,
    body: Body<4>,
    w: f64,
    h: f64,
    /// It is on its way to where it ends, and goes when it gets there.
    leaving: bool,
    /// What a folder's card showed of what is in it when it was picked up: which thing, and where
    /// from the cover's corner on a card 240 wide.
    inside: Vec<(usize, Frame)>,
}

/// A card as it is to be drawn.
pub struct Shown<'a> {
    pub board: i64,
    pub item: &'a Item,
    pub kind: Kind,
    /// Its cover, in the window.
    pub cover: Frame,
    /// How large it is drawn: 1 is a card 240 wide.
    pub k: f64,
    pub opacity: f64,
    /// How solid its name is.
    pub name: f64,
    /// A file is open out of it, so its cover is not drawn.
    pub hidden: bool,
    /// What is being dragged will go into it.
    pub target: bool,
    pub gone: bool,
    /// What a folder's card shows of what is in it.
    pub inside: Vec<Thumb<'a>>,
}

pub struct Thumb<'a> {
    pub item: &'a Item,
    pub kind: Kind,
    pub frame: Frame,
}

/// An open folder as it is to be drawn.
pub struct Sheet<'a> {
    pub id: i64,
    pub frame: Frame,
    pub radius: f64,
    /// How far open it is.
    pub p: f64,
    /// How many folders it is inside of, itself included.
    pub depth: usize,
    pub name: &'a str,
    pub count: usize,
    /// How large the board it is on is drawn.
    pub k: f64,
    pub live: bool,
    pub cards: Vec<Draw<'a>>,
}

pub enum Draw<'a> {
    Card(Shown<'a>),
    Sheet(Sheet<'a>),
}

/// What is under a point of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Card { board: i64, id: i64, name: bool },
    /// A board, beside everything on it.
    Board(i64),
    /// The name above an open folder.
    SheetName(i64),
}

/// A place on a board for the relay to keep: an item, x, y.
pub type Place = (i64, f64, f64);

/// What letting go of a card did, for the relay to be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Dropped {
    Nothing,
    /// It went into a folder.
    Into { id: i64, parent: i64, said: String },
    /// It was rested on another file: the two become a folder at `at`, which grows out of `from`.
    Pair { board: i64, places: Vec<Place>, at: (f64, f64), children: [i64; 2], from: Frame },
    /// It stays where it was let go. `moved` is set when that is on another board: item, folder, x, y.
    Placed { places: Vec<Place>, moved: Option<(i64, i64, f64, f64)> },
}

/// Where files dropped at a point go.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub into: i64,
    pub path: String,
    /// The board and the place on it, when they were not dropped on a folder's card.
    pub at: Option<(i64, f64, f64)>,
    pub frame: Frame,
}

pub struct Scene {
    pub win: Win,
    /// Off, everything is where it is going at once.
    pub motion: bool,
    boards: HashMap<i64, Board>,
    layers: Vec<Layer>,
    v: Body<3>,
    kept: Kept,
    ratios: HashMap<i64, f64>,
    failed: HashSet<i64>,
    /// The view before the first folder was opened, and the one opening moved it to.
    home: Option<(View, View)>,
    /// The view the library was last fitted to the window with. It is followed for as long as the
    /// view is not moved and nothing is put somewhere by hand.
    fit: Option<View>,
    deleted: Option<Vec<Item>>,
    /// Where in the window a card that is about to appear comes from.
    spawn: HashMap<i64, Frame>,
    /// Where files that were added without being dropped somewhere come from.
    pub dealt: Option<Frame>,
    drag: Option<Drag>,
    ghost: Option<Ghost>,
    /// The card a file is open out of: its board and itself.
    pub opened: Option<(i64, i64)>,
    clock: f64,
}

fn join(folder: &str, name: &str) -> String {
    format!("{}/{name}", if folder == "/" { "" } else { folder })
}

fn inside(f: Frame, x: f64, y: f64) -> bool {
    x >= f.left && y >= f.top && x < f.left + f.w && y < f.top + f.h
}

/// A card's cover in the window, and how large the card is drawn. A card is scaled about its middle.
fn cover_of(card: &Card, (ox, oy, k): (f64, f64, f64)) -> (Frame, f64) {
    let s = card.body.x(S);
    let total = card.body.x(H) + CAP;
    let left = card.body.x(X) + card.pushed.0 + CW * (1. - s) / 2.;
    let top = card.body.x(Y) + card.pushed.1 + total * (1. - s) / 2.;
    (Frame { left: ox + left * k, top: oy + top * k, w: CW * s * k, h: card.body.x(H) * s * k }, k * s)
}

fn stash(cards: &mut HashMap<i64, Card>, old: impl IntoIterator<Item = Item>, still: &HashSet<i64>) {
    for it in old {
        if let Some(card) = cards.get_mut(&it.id).filter(|card| card.gone.is_none() && !still.contains(&it.id)) {
            card.gone = Some(it);
            card.body.aim(&[(S, 0.86), (O, 0.)]);
        }
    }
}

impl Scene {
    pub fn new(win: Win) -> Scene {
        Scene {
            win,
            motion: true,
            boards: HashMap::new(),
            layers: vec![],
            v: Body::new([0., 0., 1.], spring::VIEW).fine(2, 0.0004),
            kept: Kept::new(),
            ratios: HashMap::new(),
            failed: HashSet::new(),
            home: None,
            fit: None,
            deleted: None,
            spawn: HashMap::new(),
            dealt: None,
            drag: None,
            ghost: None,
            opened: None,
            clock: 0.,
        }
    }

    // What is on a board

    pub fn ready(&self) -> bool {
        self.boards.contains_key(&ROOT)
    }

    pub fn board(&self, id: i64) -> Option<&Board> {
        self.boards.get(&id)
    }

    /// The library's board also shows what was deleted. That is a list, not a place.
    pub fn deleted(&self) -> bool {
        self.deleted.is_some()
    }

    fn special(&self, board: i64) -> bool {
        board == ROOT && self.deleted.is_some()
    }

    pub fn items(&self, board: i64) -> Vec<&Item> {
        match (&self.deleted, self.boards.get(&board)) {
            (Some(deleted), _) if board == ROOT => deleted.iter().collect(),
            (_, Some(b)) => b.data.items.iter().chain(b.data.inbox.iter().flat_map(|inbox| &inbox.items)).collect(),
            _ => vec![],
        }
    }

    pub fn find(&self, board: i64, id: i64) -> Option<&Item> {
        self.items(board).into_iter().find(|it| it.id == id)
    }

    /// The path of a thing on a board. What is in the Inbox is on the library's board.
    pub fn path_of(&self, board: i64, it: &Item) -> String {
        if let Some(path) = &it.path {
            return path.clone();
        }
        let Some(b) = self.boards.get(&board) else { return join("/", &it.name) };
        let inbox = b.data.inbox.as_ref().is_some_and(|inbox| it.parent == Some(inbox.id));
        join(if inbox { "/Inbox" } else { b.data.folder.path.as_deref().unwrap_or("/") }, &it.name)
    }

    fn ratio(&self, it: &Item) -> f64 {
        let head = it.head.unwrap_or(0);
        let kind = kind_of(it);
        if self.failed.contains(&head) {
            return Kind::Other.shape();
        }
        self.ratios.get(&head).filter(|_| kind.drawn()).copied().unwrap_or(kind.shape())
    }

    fn thing(&self, it: &Item) -> Thing {
        Thing { id: it.id, folder: it.is_folder(), name: it.name.clone(), mtime: it.mtime, at: it.x.zip(it.y), ratio: self.ratio(it) }
    }

    /// How wide a version's cover is for its height, once its picture has said.
    pub fn set_ratio(&mut self, head: i64, ratio: Option<f64>) {
        match ratio {
            Some(ratio) => drop(self.ratios.insert(head, ratio)),
            None => drop(self.failed.insert(head)),
        }
    }

    pub fn ratio_known(&self, head: i64) -> bool {
        self.ratios.contains_key(&head) || self.failed.contains(&head)
    }

    pub fn shape(&self, it: &Item) -> f64 {
        self.ratio(it)
    }

    // The open folders

    fn layer(&self, id: i64) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }

    fn layer_mut(&mut self, id: i64) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.id == id)
    }

    fn kids(&self, board: i64) -> Vec<i64> {
        self.layers.iter().filter(|l| l.under == board).map(|l| l.id).collect()
    }

    fn depth(&self, board: i64) -> usize {
        let mut n = 0;
        let mut at = board;
        while let Some(l) = self.layer(at) {
            n += 1;
            at = l.under;
        }
        n
    }

    /// One folder is open on a board at a time, so the open ones are a way down from the library.
    pub fn way(&self) -> Vec<i64> {
        let mut out = vec![];
        let mut at = ROOT;
        while let Some(l) = self.layers.iter().find(|l| l.under == at && !l.closing) {
            out.push(l.id);
            at = l.id;
        }
        out
    }

    /// The board of the folder that is open on top.
    pub fn top(&self) -> i64 {
        self.way().last().copied().unwrap_or(ROOT)
    }

    /// Every board that is open, the library's first.
    pub fn open(&self) -> Vec<i64> {
        std::iter::once(ROOT).chain(self.way()).collect()
    }

    /// Whether a board can be worked on: it is the library's, or a folder that has finished opening.
    pub fn live(&self, board: i64) -> bool {
        match self.layer(board) {
            Some(l) => l.live && !l.closing,
            None => self.boards.contains_key(&board),
        }
    }

    /// Whether a folder is open on a board, and not closing.
    pub fn is_open(&self, under: i64, id: i64) -> bool {
        self.layers.iter().any(|l| l.under == under && l.id == id && !l.closing)
    }

    /// `full` asks how large it is once every movement has ended, instead of how large it is now.
    fn size_of(&self, l: &Layer, full: bool) -> (f64, f64) {
        if !full {
            (l.w, l.h)
        } else if l.closing {
            (CW, l.ph)
        } else {
            room_for(self.reach(l.id, true))
        }
    }

    fn opens(&self, board: i64, full: bool) -> Vec<Open> {
        self.layers.iter().filter(|l| l.under == board).map(|l| self.size_of(l, full)).zip(self.kids(board)).map(|((w, h), id)| Open { id, w, h }).collect()
    }

    fn reach(&self, board: i64, full: bool) -> Rect {
        self.boards.get(&board).map_or(Rect::default(), |b| reach(&b.layout, &self.opens(board, full)))
    }

    /// How an open folder draws its own board: from the size its card drew it at to its real size.
    fn inner(&self, l: &Layer) -> (f64, f64, f64) {
        let p = l.p.x(0);
        let r = self.reach(l.id, false);
        let (mk, mx, my) = fit(r, CW, l.ph, 14., 0.42);
        let k = mix(mk, 1., p);
        (mix(mx + r.x0 * mk, PAD, p) - (r.x0 + l.d.x(0)) * k, mix(my + r.y0 * mk, PAD, p) - (r.y0 + l.d.x(1)) * k, k)
    }

    /// Where in the window a board begins, and how large things on it are drawn there.
    pub fn place(&self, board: i64) -> (f64, f64, f64) {
        let Some(l) = self.layer(board) else {
            let v = self.view();
            return (v.x, v.y, v.k);
        };
        let (ox, oy, k) = self.place(l.under);
        let card = self.boards.get(&l.under).and_then(|b| b.cards.get(&l.id));
        let (cx, cy) = card.map_or((0., 0.), |card| (card.body.x(X) + card.pushed.0, card.body.x(Y) + card.pushed.1));
        let (vx, vy, vk) = self.inner(l);
        (ox + (cx + vx) * k, oy + (cy + vy) * k, k * vk)
    }

    /// Sizes every open folder as far open as it is, the deepest first, and then moves what is
    /// around each aside.
    fn measure(&mut self) {
        let mut order: Vec<(usize, i64)> = self.layers.iter().map(|l| (self.depth(l.id), l.id)).collect();
        order.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, id) in order {
            let full = room_for(self.reach(id, false));
            if let Some(l) = self.layer_mut(id) {
                let p = l.p.x(0);
                l.w = mix(CW, full.0 + l.d.x(2), p).max(1.);
                l.h = mix(l.ph, full.1 + l.d.x(3), p).max(1.);
            }
        }
        let ids: Vec<i64> = self.boards.keys().copied().collect();
        for id in ids {
            let open = self.opens(id, false);
            let Some(b) = self.boards.get_mut(&id) else { continue };
            let cuts = cuts(&b.layout, &open);
            for (cid, card) in &mut b.cards {
                // A card on its way out keeps the last one.
                if let Some(at) = b.layout.pos.get(cid) {
                    card.pushed = pushed(&cuts, at.x, at.y, at.h);
                }
            }
        }
    }

    // The view

    pub fn view(&self) -> View {
        View { x: self.v.x(0), y: self.v.x(1), k: self.v.x(2) }
    }

    fn view_to(&self) -> View {
        View { x: self.v.to(0), y: self.v.to(1), k: self.v.to(2) }
    }

    fn aim_view(&mut self, to: View) {
        self.v.aim(&[(0, to.x), (1, to.y), (2, to.k)]);
    }

    fn jump_view(&mut self, to: View) {
        self.v.jump(&[(0, to.x), (1, to.y), (2, to.k)]);
    }

    /// Names are for reading. From far enough out they would be specks, so they are left out.
    pub fn far(&self) -> bool {
        self.v.x(2) < 0.4
    }

    pub fn resize(&mut self, win: Win) {
        if win == self.win {
            return;
        }
        self.win = win;
        if self.ready() {
            let to = self.view_to();
            let (x, y) = view::bound(self.reach(ROOT, true), win, to.x, to.y, to.k);
            self.v.jump(&[(0, x), (1, y)]);
        }
    }

    /// A view that is coasting stops under the pointer. One that is on its way somewhere goes on.
    pub fn touch(&mut self) {
        if self.v.free {
            self.jump_view(self.view());
            self.v.free = false;
        }
    }

    /// Takes hold of the view to move it by hand. Returns where it is.
    pub fn grab(&mut self) -> View {
        self.jump_view(self.view());
        self.v.free = false;
        self.view()
    }

    pub fn pan_to(&mut self, x: f64, y: f64) {
        let (x, y) = view::bound(self.reach(ROOT, true), self.win, x, y, self.v.x(2));
        self.v.free = false;
        self.v.jump(&[(0, x), (1, y)]);
    }

    /// Let go while moving, the view coasts on.
    pub fn fling(&mut self, vx: f64, vy: f64) {
        if self.motion && vx.hypot(vy) >= 160. {
            self.v.coast(&[(0, vx), (1, vy)]);
        }
    }

    pub fn zoom_to(&mut self, cx: f64, cy: f64, k: f64, smooth: bool) {
        let at = if smooth { self.view_to() } else { self.view() };
        let to = view::zoom(self.reach(ROOT, true), self.win, at, cx, cy, k);
        if smooth { self.aim_view(to) } else { self.jump_view(to) }
    }

    pub fn slide(&mut self, dx: f64, dy: f64) {
        let to = self.view_to();
        let (x, y) = view::bound(self.reach(ROOT, true), self.win, to.x + dx, to.y + dy, to.k);
        self.v.aim(&[(0, x), (1, y)]);
    }

    /// Shows the whole library, however small that makes it.
    pub fn see_all(&mut self) {
        let to = view::fitted(self.reach(ROOT, true), self.win, true);
        self.aim_view(to);
    }

    /// Where an open folder will be on the library's board once it and everything around it has settled.
    fn full_rect(&self, id: i64) -> Option<(f64, f64, f64, f64)> {
        let (mut x, mut y) = (0., 0.);
        let mut at_id = id;
        while let Some(l) = self.layer(at_id) {
            let under = self.boards.get(&l.under)?;
            let at = under.layout.pos.get(&l.id)?;
            let (ox, oy) = pushed(&cuts(&under.layout, &self.opens(l.under, true)), at.x, at.y, at.h);
            x += at.x + ox;
            y += at.y + oy;
            if self.layer(l.under).is_some() {
                let r = self.reach(l.under, true);
                x += PAD - r.x0;
                y += PAD - r.y0;
            }
            at_id = l.under;
        }
        let (w, h) = self.size_of(self.layer(id)?, true);
        Some((x, y, w, h))
    }

    /// Opening a folder moves the view only as far as it takes to have all of the folder in sight.
    /// Closing the last one puts the view back, unless it has been moved by hand since.
    fn reveal(&mut self, id: i64) {
        let Some(r) = self.full_rect(id) else { return };
        let was = self.view_to();
        if self.home.is_some_and(|(_, to)| !view::same(was, to)) {
            self.home = None;
        }
        let to = view::reveal(r, self.win, was);
        if view::same(was, to) {
            return;
        }
        self.home = Some((self.home.map_or(was, |(from, _)| from), to));
        self.aim_view(to);
    }

    // Showing what the relay holds

    /// Takes what the relay now holds for a board that is open. Call `relayout` after the last.
    pub fn adopt(&mut self, id: i64, data: Folder) {
        if id == ROOT && !self.boards.contains_key(&ROOT) {
            self.boards.insert(ROOT, Board { id, data, layout: Layout::default(), cards: HashMap::new(), order: vec![], minis: HashMap::new(), fresh: true });
            return;
        }
        let special = self.special(id);
        let Some(b) = self.boards.get_mut(&id) else { return };
        let old = std::mem::replace(&mut b.data, data);
        if !special {
            let still: HashSet<i64> = b.data.items.iter().chain(b.data.inbox.iter().flat_map(|inbox| &inbox.items)).map(|it| it.id).collect();
            stash(&mut b.cards, old.items.into_iter().chain(old.inbox.into_iter().flat_map(|inbox| inbox.items)), &still);
        }
        // The folder's card on the board below draws these very items, so the two never disagree.
        let (items, name) = (b.data.items.clone(), b.data.folder.name.clone());
        let Some(under) = self.layer(id).map(|l| l.under) else { return };
        if let Some(it) = self.boards.get_mut(&under).and_then(|b| b.data.items.iter_mut().find(|it| it.id == id)) {
            it.count = items.len() as i64;
            it.inside = items;
            it.name = name;
        }
    }

    /// Shows the deleted things in place of the library, or the library again.
    pub fn show_deleted(&mut self, deleted: Option<Vec<Item>>) {
        let fresh = self.deleted.is_some() != deleted.is_some();
        if let (false, Some(now), Some(b)) = (fresh, &deleted, self.boards.get_mut(&ROOT)) {
            let still = now.iter().map(|it| it.id).collect();
            stash(&mut b.cards, self.deleted.take().unwrap_or_default(), &still);
        }
        self.deleted = deleted;
        self.relayout(fresh);
    }

    /// Lays every open board out again. `fresh` starts the library's over, as when it first shows.
    pub fn relayout(&mut self, fresh: bool) {
        if !self.ready() {
            return;
        }
        self.render(ROOT, fresh);
        for id in self.way() {
            self.render(id, false);
        }
    }

    /// Lays a board out. A card is one thing for as long as its file is shown, so it moves to a new
    /// place instead of being drawn again there.
    fn render(&mut self, id: i64, fresh: bool) {
        let Some(b) = self.boards.get(&id) else { return };
        let special = self.special(id);
        let has_layer = self.layer(id).is_some();
        let before = (has_layer && !b.fresh).then(|| self.reach(id, false));
        let things = |items: &[Item]| items.iter().map(|it| self.thing(it)).collect::<Vec<_>>();
        let (own, extra) = match &self.deleted {
            Some(deleted) if special => (things(deleted), vec![]),
            _ => (things(&b.data.items), b.data.inbox.as_ref().map(|inbox| things(&inbox.items)).unwrap_or_default()),
        };
        let folders: Vec<(i64, Vec<Thing>)> = self.items(id).into_iter().filter(|it| it.is_folder()).map(|it| (it.id, things(&it.inside))).collect();
        let was_fresh = b.fresh;
        let (key, mode) = if special { (DELETED, Mode::Raw) } else { (id, Mode::Placed) };
        let layout = spots(&own, &extra, key, mode, self.win, &mut self.kept);
        let minis = folders.into_iter().map(|(fid, inside)| (fid, spots(&inside, &[], fid, Mode::Placed, self.win, &mut self.kept))).collect();
        // A folder that is open here and is not on this board any more has nowhere to be.
        for kid in self.kids(id) {
            if special || !layout.pos.contains_key(&kid) {
                self.drop_layer(kid);
            }
        }
        let starting = !has_layer && (fresh || was_fresh);
        if starting {
            for l in self.layers.iter().map(|l| l.id).collect::<Vec<_>>() {
                self.drop_layer(l);
            }
        }
        let Some(b) = self.boards.get_mut(&id) else { return };
        b.layout = layout;
        b.minis = minis;
        b.fresh = false;
        if starting {
            b.cards.clear();
            b.order.clear();
            let to = view::fitted(self.reach(ROOT, true), self.win, false);
            // It comes to rest from a little closer.
            let (w, h) = (self.win.w, self.win.h);
            self.jump_view(View { k: to.k * 1.045, x: to.x - (w / 2. - to.x) * 0.045, y: to.y - (h / 2. - to.y) * 0.045 });
            self.aim_view(to);
            self.fit = Some(to);
        } else if id == ROOT && self.layers.is_empty() && self.fit.is_some_and(|fit| view::same(self.view_to(), fit)) {
            // Until you move the view or put something somewhere, the library stays fitted to the
            // window as things are added to it.
            let to = view::fitted(self.reach(ROOT, true), self.win, false);
            self.aim_view(to);
            self.fit = Some(to);
        }
        // A folder that is still opening is drawn growing, so what is in it is simply there.
        let opening = self.layer(id).is_some_and(|l| !l.live);
        let at = self.place(id);
        let comes_up = if id == self.top() { self.dealt } else { None };
        let dragged = self.drag.as_ref().filter(|d| d.board == id).map(|d| d.id);
        let cuts = cuts(&self.boards[&id].layout, &self.opens(id, false));
        let ids: Vec<i64> = self.items(id).iter().map(|it| it.id).collect();
        let motion = self.motion;
        let mut entering = 0.;
        let Some(b) = self.boards.get_mut(&id) else { return };
        for cid in ids {
            let Some(p) = b.layout.pos.get(&cid).copied() else { continue };
            if !b.cards.contains_key(&cid) {
                let mut body = Body::new([p.x, p.y, p.ph, 0.9, 0.], spring::LAYOUT).fine(S, 0.002).fine(O, 0.01);
                // A card that comes from somewhere starts there: the pair a new folder was made
                // from, or the line files were added from.
                let own = self.spawn.remove(&cid);
                if opening {
                    body.jump(&[(S, 1.), (O, 1.)]);
                } else if let Some(r) = own.or(comes_up) {
                    let s = (r.w / at.2 / CW).clamp(0.05, 1.2);
                    let (ox, oy) = pushed(&cuts, p.x, p.y, p.h);
                    let x = (r.left - at.0) / at.2 - ox - (1. - s) * CW / 2.;
                    let y = (r.top - at.1) / at.2 - oy - (1. - s) * p.h / 2.;
                    body.jump(&[(X, x), (Y, y), (S, s), (O, if own.is_some() { 1. } else { 0. })]);
                }
                if motion && !opening {
                    body.wait = (entering * 16f64).min(320.);
                    entering += 1.;
                }
                b.cards.insert(cid, Card { body, pushed: (0., 0.), gone: None });
                b.order.retain(|other| *other != cid);
                b.order.push(cid);
            }
            let Some(card) = b.cards.get_mut(&cid) else { continue };
            card.gone = None;
            card.body.aim(&[(X, p.x), (Y, p.y), (H, p.ph), (S, 1.), (O, if dragged == Some(cid) { 0.22 } else { 1. })]);
        }
        if let Some(before) = before {
            // What is in an open folder changed. The folder goes from the size it had to the size it
            // needs, at the pace its cards move, instead of being the new size at once.
            let after = self.reach(id, false);
            let (was, is) = (room_for(before), room_for(after));
            if let Some(l) = self.layer_mut(id) {
                let off = [l.d.x(0), l.d.x(1), l.d.x(2), l.d.x(3)];
                l.d.jump(&[(0, off[0] + before.x0 - after.x0), (1, off[1] + before.y0 - after.y0), (2, off[2] + was.0 - is.0), (3, off[3] + was.1 - is.1)]);
                l.d.aim(&[(0, 0.), (1, 0.), (2, 0.), (3, 0.)]);
            }
        }
        self.measure();
    }

    // Opening and closing folders

    /// Opens a folder on the board its card is on: its card becomes the folder, what the card showed
    /// small grows to its real size where it is, and the board around it moves aside. `data` is what
    /// the relay holds for it, when that is already known; otherwise it starts from what its card shows.
    pub fn unfold(&mut self, id: i64, under: i64, data: Option<Folder>) -> bool {
        let Some(at) = self.boards.get(&under).and_then(|b| b.layout.pos.get(&id)).copied() else { return false };
        if self.layer(under).is_some_and(|l| l.closing) || self.is_open(under, id) {
            return false;
        }
        // One folder is open on a board at a time: the others on this one close as this one opens.
        for other in self.kids(under) {
            if other != id {
                self.close(other);
            }
        }
        if self.layer(id).is_some() {
            // Still closing: it turns round from where it is.
            if let Some(data) = data {
                self.adopt(id, data);
                self.render(id, false);
            }
        } else {
            let Some(ub) = self.boards.get(&under) else { return false };
            let Some(it) = ub.data.items.iter().find(|it| it.id == id && it.is_folder()) else { return false };
            let seed = data.unwrap_or_else(|| Folder {
                folder: Item { path: Some(join(ub.data.folder.path.as_deref().unwrap_or("/"), &it.name)), ..it.clone() },
                crumbs: ub.data.crumbs.iter().cloned().chain([(id, it.name.clone())]).collect(),
                items: it.inside.clone(),
                inbox: None,
                files: ub.data.files,
                bytes: ub.data.bytes,
            });
            self.boards.insert(id, Board { id, data: seed, layout: Layout::default(), cards: HashMap::new(), order: vec![], minis: HashMap::new(), fresh: true });
            self.layers.push(Layer {
                id,
                under,
                ph: at.ph,
                w: CW,
                h: at.ph,
                p: Body::new([0.], spring::OPEN).fine(0, 0.0004),
                d: Body::new([0.; 4], spring::LAYOUT),
                closing: false,
                live: false,
            });
            self.render(id, false);
        }
        if let Some(l) = self.layer_mut(id) {
            l.closing = false;
            l.p.aim(&[(0, 1.)]);
        }
        self.reveal(id);
        true
    }

    fn close(&mut self, id: i64) {
        for kid in self.kids(id) {
            self.close(kid);
        }
        if let Some(l) = self.layer_mut(id).filter(|l| !l.closing) {
            l.closing = true;
            l.live = false;
            l.p.aim(&[(0, 0.)]);
        }
    }

    /// Closes a folder and every folder open in it. They go back into their cards together.
    pub fn fold(&mut self, id: i64) {
        if self.layer(id).is_none_or(|l| l.closing) {
            return;
        }
        self.close(id);
        if self.way().is_empty() {
            if let Some((from, to)) = self.home.take() {
                if view::same(self.view_to(), to) {
                    self.aim_view(from);
                }
            }
        }
    }

    /// Closes what is open on a board. Returns whether anything was.
    pub fn fold_on(&mut self, board: i64) -> bool {
        let open: Vec<i64> = self.layers.iter().filter(|l| l.under == board && !l.closing).map(|l| l.id).collect();
        for id in &open {
            self.fold(*id);
        }
        !open.is_empty()
    }

    /// Takes a folder that has closed, or has nowhere to be, off the canvas.
    fn drop_layer(&mut self, id: i64) {
        for kid in self.kids(id) {
            self.drop_layer(kid);
        }
        self.layers.retain(|l| l.id != id);
        self.boards.remove(&id);
    }

    /// Shows a folder, given the folders on the way to it from the library: what is open and not on
    /// the way closes, and the rest of the way opens. `data` holds what the relay sent for each.
    pub fn go(&mut self, path: &[i64], mut data: HashMap<i64, Folder>) -> bool {
        let open = self.way();
        let same = open.iter().zip(path).take_while(|(a, b)| a == b).count();
        if let Some(first) = open.get(same) {
            self.fold(*first);
        }
        let mut under = if same > 0 { path[same - 1] } else { ROOT };
        for id in &path[same..] {
            if !self.unfold(*id, under, data.remove(id)) {
                return false;
            }
            under = *id;
        }
        true
    }

    // Time

    /// Moves everything on by `dt` seconds. Returns whether anything is still moving.
    pub fn tick(&mut self, dt: f64) -> bool {
        // A window that drew nothing for a while has not waited that long for anything.
        let dt = dt.clamp(0., 0.05);
        self.clock += dt;
        let motion = self.motion;
        let mut moving = self.v.step(dt, motion) == Step::Moving;
        if self.v.free && self.ready() {
            // Coasting, it stops at the edge of what there is.
            let (x, y) = view::bound(self.reach(ROOT, true), self.win, self.v.x(0), self.v.x(1), self.v.x(2));
            for (n, to) in [(0, x), (1, y)] {
                if to != self.v.x(n) {
                    self.v.s[n].x = to;
                    self.v.s[n].v = 0.;
                }
            }
        }
        for b in self.boards.values_mut() {
            b.cards.retain(|_, card| {
                moving |= card.body.step(dt, motion) == Step::Moving;
                card.gone.is_none() || card.body.live()
            });
            b.order.retain(|id| b.cards.contains_key(id));
        }
        let mut closed = vec![];
        for l in &mut self.layers {
            match l.p.step(dt, motion) {
                Step::Moving => moving = true,
                Step::Arrived if l.closing => closed.push(l.id),
                Step::Arrived => l.live = true,
                Step::Resting => {}
            }
            moving |= l.d.step(dt, motion) == Step::Moving;
        }
        for id in closed {
            self.drop_layer(id);
        }
        if let Some(ghost) = &mut self.ghost {
            match ghost.body.step(dt, motion) {
                Step::Moving => moving = true,
                _ if ghost.leaving => self.ghost = None,
                _ => {}
            }
        }
        // Another file takes a card only when it rests there for a moment.
        let clock = self.clock;
        let mut arm = None;
        if let Some(over) = self.drag.as_mut().and_then(|d| d.over.as_mut()).filter(|over| !over.armed) {
            moving = true;
            if clock - over.since >= DWELL {
                over.armed = true;
                arm = Some(over.target.clone());
            }
        }
        if let Some(target) = arm {
            self.lean(&target, 1.06);
        }
        self.measure();
        moving
    }

    /// Whether a drag is waiting on time alone.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    // Drawing

    pub fn draw(&self) -> Vec<Draw<'_>> {
        self.draw_board(ROOT, if self.far() { 0. } else { 1. })
    }

    fn draw_board(&self, id: i64, names: f64) -> Vec<Draw<'_>> {
        let Some(b) = self.boards.get(&id) else { return vec![] };
        let at = self.place(id);
        let items: HashMap<i64, &Item> = self.items(id).into_iter().map(|it| (it.id, it)).collect();
        let target = self.drag.as_ref().and_then(|d| d.over.as_ref()).filter(|over| over.armed).and_then(|over| match over.target {
            Target::Card { board, id: card } if board == id => Some(card),
            _ => None,
        });
        let mut out = vec![];
        for cid in &b.order {
            let Some(card) = b.cards.get(cid) else { continue };
            // An open folder is drawn in place of its card.
            if self.layers.iter().any(|l| l.under == id && l.id == *cid) {
                continue;
            }
            let Some(item) = card.gone.as_ref().or_else(|| items.get(cid).copied()) else { continue };
            let (cover, k) = cover_of(card, at);
            let thumbs = b.minis.get(cid).filter(|_| item.is_folder()).map(|mini| {
                // A folder's card is its board seen from far away: the same things in the same places.
                let (mk, mx, my) = fit(mini.rect, CW, card.body.x(H), 14., 0.42);
                let thumb = |c| mini.pos.get(&Item::id(c)).map(move |p| Thumb { item: c, kind: kind_of(c), frame: Frame { left: cover.left + (mx + p.x * mk) * k, top: cover.top + (my + p.y * mk) * k, w: CW * mk * k, h: p.ph * mk * k } });
                item.inside.iter().filter_map(thumb).collect()
            });
            out.push(Draw::Card(Shown {
                board: id,
                item,
                kind: kind_of(item),
                cover,
                k,
                opacity: card.body.x(O).clamp(0., 1.),
                name: names,
                hidden: self.opened == Some((id, *cid)),
                target: target == Some(*cid),
                gone: card.gone.is_some(),
                inside: thumbs.unwrap_or_default(),
            }));
        }
        for l in self.layers.iter().filter(|l| l.under == id) {
            let (Some(card), Some(inner)) = (b.cards.get(&l.id), self.boards.get(&l.id)) else { continue };
            let q = l.p.x(0).clamp(0., 1.);
            let frame = Frame { left: at.0 + (card.body.x(X) + card.pushed.0) * at.2, top: at.1 + (card.body.x(Y) + card.pushed.1) * at.2, w: l.w * at.2, h: l.h * at.2 };
            out.push(Draw::Sheet(Sheet {
                id: l.id,
                frame,
                radius: mix(20., 28., q) * at.2,
                p: q,
                depth: self.depth(l.id),
                name: &inner.data.folder.name,
                count: inner.data.items.len(),
                k: at.2,
                live: l.live,
                cards: self.draw_board(l.id, names.min((q * 3. - 1.4).clamp(0., 1.))),
            }));
        }
        out
    }

    /// A card's cover in the window.
    pub fn cover_frame(&self, board: i64, id: i64) -> Option<Frame> {
        let card = self.boards.get(&board)?.cards.get(&id).filter(|card| card.gone.is_none())?;
        Some(cover_of(card, self.place(board)).0)
    }

    /// A board in the window: the window itself, or the open folder's frame.
    pub fn board_frame(&self, board: i64) -> Frame {
        let whole = Frame { left: 0., top: 0., w: self.win.w, h: self.win.h };
        let Some(l) = self.layer(board) else { return whole };
        let at = self.place(l.under);
        let card = self.boards.get(&l.under).and_then(|b| b.cards.get(&l.id));
        card.map_or(whole, |card| Frame { left: at.0 + (card.body.x(X) + card.pushed.0) * at.2, top: at.1 + (card.body.x(Y) + card.pushed.1) * at.2, w: l.w * at.2, h: l.h * at.2 })
    }

    /// What is under a point of the window.
    pub fn hit(&self, x: f64, y: f64) -> Hit {
        fn walk(draws: &[Draw], x: f64, y: f64) -> Option<Hit> {
            for draw in draws.iter().rev() {
                match draw {
                    Draw::Sheet(s) => {
                        // Its name sits above its corner, outside it.
                        let k = s.k.max(0.85);
                        let name = Frame { left: s.frame.left, top: s.frame.top - 25. * k, w: (s.name.chars().count() as f64 * 7.5 + 40.) * k, h: 25. * k };
                        if s.live && inside(name, x, y) {
                            return Some(Hit::SheetName(s.id));
                        }
                        if !inside(s.frame, x, y) {
                            continue;
                        }
                        // One that is still opening or closing is its card.
                        return Some(if s.live { walk(&s.cards, x, y).unwrap_or(Hit::Board(s.id)) } else { Hit::Board(s.id) });
                    }
                    Draw::Card(c) if !c.gone => {
                        let whole = Frame { h: c.cover.h + CAP * c.k, ..c.cover };
                        if inside(whole, x, y) {
                            return Some(Hit::Card { board: c.board, id: c.item.id, name: y >= c.cover.top + c.cover.h });
                        }
                    }
                    Draw::Card(_) => {}
                }
            }
            None
        }
        match walk(&self.draw(), x, y) {
            // A folder that is not open yet is still its card.
            Some(Hit::Board(id)) if !self.live(id) => self.layer(id).map_or(Hit::Board(ROOT), |l| Hit::Card { board: l.under, id, name: false }),
            Some(hit) => hit,
            None => Hit::Board(ROOT),
        }
    }

    // Dragging. The card stays in its place, faded, while a copy follows the pointer on a spring.
    // Let go over a board, it stays where it was let go. A folder, or a part of the path, takes it.
    // Rested on another file for a moment, the two become a folder.

    pub fn start_drag(&mut self, board: i64, id: i64, x: f64, y: f64) -> bool {
        if self.special(board) || !self.live(board) {
            return false;
        }
        let (Some(item), Some(cover)) = (self.find(board, id).cloned(), self.cover_frame(board, id)) else { return false };
        let kk = cover.w / CW;
        let grab = (x - cover.left, y - cover.top);
        self.fit = None;
        let mut body = Body::new([cover.left, cover.top, 1., 1.], spring::FOLLOW).fine(2, 0.002).fine(3, 0.01);
        body.aim(&[(0, x - grab.0), (1, y - grab.1), (2, 1.05)]);
        let inside = self.boards.get(&board).and_then(|b| b.minis.get(&id).zip(b.cards.get(&id))).map_or(vec![], |(mini, card)| {
            let (mk, mx, my) = fit(mini.rect, CW, card.body.x(H), 14., 0.42);
            let at = |(n, c): (usize, &Item)| mini.pos.get(&c.id).map(|p| (n, Frame { left: mx + p.x * mk, top: my + p.y * mk, w: CW * mk, h: p.ph * mk }));
            item.inside.iter().enumerate().filter_map(at).collect()
        });
        self.ghost = Some(Ghost { item: item.clone(), body, w: cover.w, h: cover.h + CAP * kk, leaving: false, inside });
        if let Some(card) = self.boards.get_mut(&board).and_then(|b| b.cards.get_mut(&id)) {
            card.body.aim(&[(O, 0.22), (S, 0.97)]);
        }
        self.drag = Some(Drag { id, board, item, kk, grab, at: (x, y), rest: (x, y), over: None });
        true
    }

    /// Makes the card something is about to go into a little larger, or its own size again.
    fn lean(&mut self, target: &Target, s: f64) {
        if let Target::Card { board, id } = target {
            if let Some(card) = self.boards.get_mut(board).and_then(|b| b.cards.get_mut(id)) {
                card.body.aim(&[(S, s)]);
            }
        }
    }

    /// The pointer moved with a card in hand. `crumbs` are the parts of the path that take what is
    /// dropped on them: the folder, where it is in the window, and its name.
    pub fn move_drag(&mut self, x: f64, y: f64, crumbs: &[(i64, Frame, String)]) {
        let Some(d) = &self.drag else { return };
        let over = match self.hit(x, y) {
            Hit::Card { board, id, .. } if (board, id) != (d.board, d.id) && !self.special(board) => self.find(board, id).zip(self.cover_frame(board, id)).map(|(it, cover)| Over {
                target: Target::Card { board, id },
                name: it.name.clone(),
                folder: it.is_folder(),
                frame: Frame { h: cover.h + CAP * cover.w / CW, ..cover },
                armed: it.is_folder(),
                since: self.clock,
            }),
            Hit::Card { .. } => None,
            _ => crumbs.iter().find(|(into, frame, _)| inside(*frame, x, y) && Some(*into) != d.item.parent && *into != d.id).map(|(into, frame, name)| Over {
                target: Target::Crumb(*into),
                name: name.clone(),
                folder: true,
                frame: *frame,
                armed: true,
                since: self.clock,
            }),
        };
        let Some(d) = &mut self.drag else { return };
        d.at = (x, y);
        if let Some(ghost) = &mut self.ghost {
            ghost.body.aim(&[(0, x - d.grab.0), (1, y - d.grab.1)]);
        }
        let moved = (x - d.rest.0).hypot(y - d.rest.1) > 14.;
        let same = over.as_ref().map(|o| &o.target) == d.over.as_ref().map(|o| &o.target);
        if same && (over.is_none() || d.over.as_ref().is_some_and(|o| o.armed) || !moved) {
            return;
        }
        // Moving on over the same file starts the wait again.
        let was = std::mem::replace(&mut d.over, over).map(|o| o.target);
        d.rest = (x, y);
        let now = d.over.as_ref().filter(|o| o.armed).map(|o| o.target.clone());
        if let Some(was) = was {
            self.lean(&was, 1.);
        }
        if let Some(now) = now {
            self.lean(&now, 1.06);
        }
    }

    /// What letting go here would do, in a few words, once it would do something.
    pub fn drag_says(&self) -> Option<String> {
        let over = self.drag.as_ref()?.over.as_ref().filter(|over| over.armed)?;
        Some(match (&over.target, over.folder) {
            (Target::Crumb(_), _) => format!("move to {}", over.name),
            (_, true) => format!("put in {}", over.name),
            (_, false) => format!("new folder with {}", over.name),
        })
    }

    /// The part of the path that would take what is being dragged.
    pub fn drag_crumb(&self) -> Option<i64> {
        match self.drag.as_ref()?.over.as_ref()?.target {
            Target::Crumb(into) => Some(into),
            Target::Card { .. } => None,
        }
    }

    /// The copy that follows the pointer: the thing, its cover in the window, how large it is drawn
    /// and how solid.
    pub fn ghost(&self) -> Option<(&Item, Frame, f64, f64)> {
        let g = self.ghost.as_ref()?;
        let s = g.body.x(2);
        let cover_h = g.h - CAP * g.w / CW;
        // It is scaled about its middle, name included.
        let frame = Frame { left: g.body.x(0) + g.w * (1. - s) / 2., top: g.body.x(1) + g.h * (1. - s) / 2., w: g.w * s, h: cover_h * s };
        Some((&g.item, frame, s * g.w / CW, g.body.x(3).clamp(0., 1.)))
    }

    /// What a folder that is being carried shows of what is in it. Unlike a card's, these are placed
    /// from the corner of its cover.
    pub fn ghost_inside(&self) -> Vec<Thumb<'_>> {
        let Some((g, (_, _, k, _))) = self.ghost.as_ref().zip(self.ghost()) else { return vec![] };
        let thumb = |(n, f): &(usize, Frame)| g.item.inside.get(*n).map(|it| Thumb { item: it, kind: kind_of(it), frame: Frame { left: f.left * k, top: f.top * k, w: f.w * k, h: f.h * k } });
        g.inside.iter().filter_map(thumb).collect()
    }

    /// The first time something is put somewhere on a board that was laid out for you, everything on
    /// it keeps the place you see it in. Returns those places for the relay.
    fn settle(&mut self, board: i64) -> Vec<Place> {
        if board == ROOT {
            self.fit = None;
        }
        if self.special(board) {
            return vec![];
        }
        let Some(b) = self.boards.get_mut(&board).filter(|b| !b.layout.arranged) else { return vec![] };
        let mut out = vec![];
        for it in &mut b.data.items {
            if let Some(p) = b.layout.pos.get(&it.id) {
                (it.x, it.y) = (Some(round(p.x)), Some(round(p.y)));
                out.push((it.id, round(p.x), round(p.y)));
            }
        }
        out
    }

    pub fn end_drag(&mut self, cancelled: bool) -> Dropped {
        let Some(d) = self.drag.take() else { return Dropped::Nothing };
        if let Some(over) = &d.over {
            self.lean(&over.target.clone(), 1.);
        }
        let it = d.item;
        let home = self.cover_frame(d.board, d.id);
        let Some(ghost) = &mut self.ghost else { return Dropped::Nothing };
        ghost.leaving = true;
        let (gw, gh) = (ghost.w, ghost.h);
        let back = |scene: &mut Scene| {
            if let Some(card) = scene.boards.get_mut(&d.board).and_then(|b| b.cards.get_mut(&d.id)) {
                card.body.aim(&[(O, 1.), (S, 1.)]);
            }
            match (home, &mut scene.ghost) {
                (Some(home), Some(ghost)) => ghost.body.aim(&[(0, home.left), (1, home.top), (2, 1.)]),
                _ => scene.ghost = None,
            }
            Dropped::Nothing
        };
        if cancelled {
            return back(self);
        }
        if let Some(over) = d.over.filter(|over| over.armed) {
            let t = over.frame;
            let Some(at) = (match over.target {
                Target::Card { board, id } if !over.folder => self.boards.get(&board).and_then(|b| b.layout.pos.get(&id)).copied().map(Some),
                _ => Some(None),
            }) else {
                return back(self);
            };
            if let Some(ghost) = &mut self.ghost {
                ghost.body.aim(&[(0, t.left + t.w / 2. - gw / 2.), (1, t.top + t.h / 2. - gh / 2.), (2, 0.2), (3, 0.)]);
            }
            return match (over.target, at) {
                (Target::Crumb(into), _) => Dropped::Into { id: it.id, parent: into, said: format!("Moved {} to {}.", it.name, over.name) },
                (Target::Card { board, id }, Some(at)) => Dropped::Pair { board, places: self.settle(board), at: (round(at.x), round(at.y)), children: [id, it.id], from: t },
                (Target::Card { id, .. }, None) => Dropped::Into { id: it.id, parent: id, said: format!("Put {} in {}.", it.name, over.name) },
            };
        }
        // Let go over a board, whichever folder's it is, it is on that board, there.
        let tb = match self.hit(d.at.0, d.at.1) {
            Hit::Card { board, .. } | Hit::Board(board) => board,
            Hit::SheetName(id) => self.layer(id).map_or(ROOT, |l| l.under),
        };
        if self.special(tb) || !self.live(tb) {
            return back(self);
        }
        let at = self.place(tb);
        let let_go = ((d.at.0 - at.0) / at.2 - d.grab.0 / d.kk, (d.at.1 - at.1) / at.2 - d.grab.1 / d.kk);
        let height = tall(self.ratio(&it)) + CAP;
        let board_cuts = |scene: &Scene| scene.boards.get(&tb).map(|b| cuts(&b.layout, &scene.opens(tb, false))).unwrap_or_default();
        let (x, y) = unpush(&board_cuts(self), let_go.0, let_go.1, height);
        let (x, y) = (round(x), round(y));
        let mut places = self.settle(tb);
        let stays = d.board == tb && it.parent == Some(tb);
        if stays {
            if let Some(mine) = self.boards.get_mut(&tb).and_then(|b| b.data.items.iter_mut().find(|other| other.id == it.id)) {
                (mine.x, mine.y) = (Some(x), Some(y));
            }
            places.retain(|place| place.0 != it.id);
            places.push((it.id, x, y));
        } else {
            // It comes from somewhere else: the Inbox, or another folder's board.
            if let Some(from) = self.boards.get_mut(&d.board) {
                from.data.items.retain(|other| other.id != it.id);
                if let Some(inbox) = &mut from.data.inbox {
                    inbox.items.retain(|other| other.id != it.id);
                }
                if d.board != tb {
                    stash(&mut from.cards, [it.clone()], &HashSet::new());
                }
            }
            if let Some(to) = self.boards.get_mut(&tb) {
                to.data.items.push(Item { x: Some(x), y: Some(y), parent: Some(tb), path: None, ..it.clone() });
            }
        }
        // What is seen is where it is: the card is there at once, under the copy, which fades.
        self.render(d.board, false);
        if tb != d.board {
            self.render(tb, false);
        }
        // Let go in the room an open folder has made, which is no place of its own, it goes on from
        // there to the nearest place that is.
        let (px, py) = pushed(&board_cuts(self), x, y, height);
        if let Some(b) = self.boards.get_mut(&tb) {
            let ph = b.layout.pos.get(&it.id).map_or(height - CAP, |p| p.ph);
            if let Some(card) = b.cards.get_mut(&it.id) {
                card.body.wait = 0.;
                card.body.jump(&[(X, let_go.0 - px), (Y, let_go.1 - py), (H, ph), (S, 1.), (O, 1.)]);
                card.body.aim(&[(X, x), (Y, y)]);
            }
            b.order.retain(|other| *other != it.id);
            b.order.push(it.id);
        }
        if let Some(ghost) = &mut self.ghost {
            ghost.body.aim(&[(0, d.at.0 - d.grab.0), (1, d.at.1 - d.grab.1), (2, at.2 / d.kk), (3, 0.)]);
        }
        self.measure();
        Dropped::Placed { places, moved: (!stays).then_some((it.id, tb, x, y)) }
    }

    /// A card that is about to appear on a board grows out of this place in the window.
    pub fn spawn(&mut self, id: i64, from: Frame) {
        self.spawn.insert(id, from);
    }

    // Changing a board

    /// Where files dropped at a point of the window go: into the folder whose card they are over,
    /// or onto the board under them, there.
    pub fn drop_zone(&self, x: f64, y: f64) -> Option<Zone> {
        if self.deleted() {
            return None;
        }
        let over = match self.hit(x, y) {
            Hit::Card { board, id, .. } => {
                let (it, b) = (self.find(board, id)?, self.boards.get(&board)?);
                if it.is_folder() {
                    let cover = self.cover_frame(board, id)?;
                    return Some(Zone { into: id, path: join(b.data.folder.path.as_deref().unwrap_or("/"), &it.name), at: None, frame: cover });
                }
                board
            }
            Hit::Board(board) => board,
            Hit::SheetName(id) => id,
        };
        let board = if self.live(over) { over } else { self.top() };
        let b = self.boards.get(&board)?;
        let at = self.place(board);
        let (px, py) = unpush(&cuts(&b.layout, &self.opens(board, false)), (x - at.0) / at.2 - CW / 2., (y - at.1) / at.2 - 70., 200.);
        Some(Zone { into: board, path: b.data.folder.path.clone().unwrap_or_else(|| "/".into()), at: Some((board, px, py)), frame: self.board_frame(board) })
    }

    /// Says a board is about to be given things at places of their own, so what is on it keeps the
    /// places it is seen in. Returns those for the relay.
    pub fn settle_for_drop(&mut self, board: i64) -> Vec<Place> {
        self.settle(board)
    }

    /// A place for a new, empty folder: as near the middle of what is in view as there is room for
    /// it. In an open folder that is no further than just outside its own things, so the folder does
    /// not grow to wherever the window happens to be looking. Returns the places to keep first.
    pub fn new_folder(&mut self, board: i64) -> Option<(Vec<Place>, f64, f64)> {
        if self.special(board) || !self.live(board) {
            return None;
        }
        let at = self.place(board);
        let places = self.settle(board);
        let b = self.boards.get(&board)?;
        let h = round(CW / Kind::Folder.shape()) + CAP;
        let (mut x, mut y) = unpush(&cuts(&b.layout, &self.opens(board, false)), (self.win.w / 2. - at.0) / at.2 - CW / 2., (self.win.h / 2. - at.1) / at.2 - 110., h);
        let r = b.layout.rect;
        if self.layer(board).is_some() {
            (x, y) = (x.clamp(r.x0, r.x1 + GAP), y.clamp(r.y0, r.y1 + GAP));
        }
        let (x, y) = clear_spot(&b.layout.pos, x, y, CW, h);
        Some((places, x, y))
    }

    /// Lays a board out in columns again and keeps it that way. Returns the places to keep, and the
    /// ones there were, to go back to.
    pub fn tidy(&mut self, board: i64) -> Option<(Vec<Place>, Option<Vec<Place>>)> {
        if self.special(board) || !self.live(board) {
            return None;
        }
        let b = self.boards.get(&board).filter(|b| !b.data.items.is_empty())?;
        let seen = |it: &Item| b.layout.pos.get(&it.id).map_or((0., 0.), |p| (round(p.x), round(p.y)));
        let was = b.layout.arranged.then(|| b.data.items.iter().map(|it| (it.id, it.x.unwrap_or(seen(it).0), it.y.unwrap_or(seen(it).1))).collect());
        let things: Vec<Thing> = b.data.items.iter().map(|it| self.thing(it)).collect();
        let columns = spots(&things, &[], board, Mode::Columns, self.win, &mut self.kept);
        let b = self.boards.get_mut(&board)?;
        let mut places = vec![];
        for it in &mut b.data.items {
            if let Some(p) = columns.pos.get(&it.id) {
                (it.x, it.y) = (Some(round(p.x)), Some(round(p.y)));
                places.push((it.id, round(p.x), round(p.y)));
            }
        }
        self.render(board, false);
        self.refit(board);
        Some((places, was))
    }

    /// The library is fitted to the window again; an open folder is kept in sight.
    pub fn refit(&mut self, board: i64) {
        if board == ROOT {
            let to = view::fitted(self.reach(ROOT, true), self.win, false);
            self.aim_view(to);
            self.fit = Some(to);
        } else {
            self.reveal(board);
        }
    }

    /// Puts things at places, as when a tidying is undone.
    pub fn put(&mut self, board: i64, places: &[Place]) {
        if let Some(b) = self.boards.get_mut(&board) {
            for (id, x, y) in places {
                if let Some(it) = b.data.items.iter_mut().find(|it| it.id == *id) {
                    (it.x, it.y) = (Some(*x), Some(*y));
                }
            }
        }
        self.render(board, false);
        self.refit(board);
    }
}
