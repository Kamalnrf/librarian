//! Where things go on a board. A thing is where it was put. A board nobody has arranged is laid out
//! in columns, and what has no place yet (and, on the library, what agents left in the Inbox) is set
//! beside the rest, a little apart, until it is put somewhere.

use std::collections::HashMap;

use crate::round;

/// A card's width on a board.
pub const CW: f64 = 240.;
pub const GAP: f64 = 30.;
/// The height of the name under a card.
pub const CAP: f64 = 30.;

/// What the layout needs to know about a thing.
#[derive(Clone, Debug)]
pub struct Thing {
    pub id: i64,
    pub folder: bool,
    pub name: String,
    pub mtime: i64,
    pub at: Option<(f64, f64)>,
    /// How wide its cover is for its height.
    pub ratio: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pos {
    pub x: f64,
    pub y: f64,
    /// Cover and name together.
    pub h: f64,
    /// The cover alone.
    pub ph: f64,
    /// Set beside the rest, with no place of its own yet.
    pub loose: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub fn w(&self) -> f64 {
        self.x1 - self.x0
    }

    pub fn h(&self) -> f64 {
        self.y1 - self.y0
    }
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub pos: HashMap<i64, Pos>,
    pub rect: Rect,
    /// Where what has no place yet begins.
    pub loose_at: Option<(f64, f64)>,
    /// Somebody has put at least one thing somewhere.
    pub arranged: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Things are where they were put.
    Placed,
    /// Columns, in the order given.
    Raw,
    /// Columns, whatever was put where.
    Columns,
}

/// The size of the window, which decides how many columns a board is laid out in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Win {
    pub w: f64,
    pub h: f64,
}

/// How many columns each board was last laid out in. A board keeps its number while the right
/// number is no more than one away, so resizing the window a little does not reshuffle it.
pub type Kept = HashMap<i64, usize>;

pub fn tall(ratio: f64) -> f64 {
    round(CW / ratio)
}

pub fn extent<'a>(pos: impl IntoIterator<Item = &'a Pos>) -> Rect {
    let mut r = Rect { x0: f64::INFINITY, y0: f64::INFINITY, x1: f64::NEG_INFINITY, y1: f64::NEG_INFINITY };
    for p in pos {
        r = Rect { x0: r.x0.min(p.x), y0: r.y0.min(p.y), x1: r.x1.max(p.x + CW), y1: r.y1.max(p.y + p.h) };
    }
    if r.x0.is_finite() { r } else { Rect::default() }
}

/// Folders first by name, then files newest first. Names compare without regard to case; the web
/// page compares by the reader's language, which can order accented names differently.
fn by_kind(a: &Thing, b: &Thing) -> std::cmp::Ordering {
    let name = |a: &Thing, b: &Thing| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name));
    b.folder.cmp(&a.folder).then_with(|| if a.folder { name(a, b) } else { b.mtime.cmp(&a.mtime).then_with(|| name(a, b)) })
}

fn cols_for(list: &[&Thing], key: i64, win: Win, kept: &mut Kept) -> usize {
    let sum: f64 = list.iter().map(|it| tall(it.ratio) + CAP + GAP).sum();
    let shape = (win.w / win.h).clamp(0.55, 1.9);
    let most = list.len().max(1);
    let ideal = if win.w < 760. { 2 } else { round((shape * sum / (CW + GAP)).sqrt()) as usize }.clamp(1, most);
    let cols = match kept.get(&key) {
        Some(&was) if was.abs_diff(ideal) <= 1 && was <= most => was,
        _ => ideal,
    };
    kept.insert(key, cols);
    cols
}

pub fn spots(own: &[Thing], extra: &[Thing], key: i64, mode: Mode, win: Win, kept: &mut Kept) -> Layout {
    let mut pos: HashMap<i64, Pos> = HashMap::new();
    fn flow(pos: &mut HashMap<i64, Pos>, list: &[&Thing], x0: f64, y0: f64, cols: usize, loose: bool) {
        let mut tops = vec![y0; cols];
        for it in list {
            // The shortest column takes the next thing; the leftmost of equals.
            let mut c = 0;
            for j in 1..cols {
                if tops[j] < tops[c] - 0.5 {
                    c = j;
                }
            }
            let ph = tall(it.ratio);
            pos.insert(it.id, Pos { x: x0 + c as f64 * (CW + GAP), y: tops[c], h: ph + CAP, ph, loose });
            tops[c] += ph + CAP + GAP;
        }
    }
    let placed: Vec<&Thing> = if mode == Mode::Placed { own.iter().filter(|it| it.at.is_some()).collect() } else { vec![] };
    let mut fresh: Vec<&Thing> = extra.iter().collect();
    if !placed.is_empty() {
        for it in &placed {
            let (x, y) = it.at.unwrap_or_default();
            let ph = tall(it.ratio);
            pos.insert(it.id, Pos { x, y, h: ph + CAP, ph, loose: false });
        }
        fresh = own.iter().filter(|it| it.at.is_none()).chain(extra).collect();
    } else if !own.is_empty() {
        let mut list: Vec<&Thing> = own.iter().collect();
        if mode != Mode::Raw {
            list.sort_by(|a, b| by_kind(a, b));
        }
        let cols = cols_for(&list, key, win, kept);
        flow(&mut pos, &list, 0., 0., cols, false);
    }
    let mut rect = extent(pos.values());
    let mut loose_at = None;
    if !fresh.is_empty() {
        let cols = if fresh.len() > 3 { 2 } else { 1 };
        if !pos.is_empty() {
            loose_at = Some((rect.x1 + 96., rect.y0));
        }
        fresh.sort_by(|a, b| by_kind(a, b));
        let (x, y) = loose_at.unwrap_or_default();
        flow(&mut pos, &fresh, x, y, cols, true);
        rect = extent(pos.values());
    }
    Layout { pos, rect, loose_at, arranged: !placed.is_empty() }
}

/// How a rectangle is shown whole inside w × h: its scale, and where its origin goes.
pub fn fit(rect: Rect, w: f64, h: f64, pad: f64, most: f64) -> (f64, f64, f64) {
    let k = most.min((w - 2. * pad) / rect.w().max(1.)).min((h - 2. * pad) / rect.h().max(1.));
    (k, (w - rect.w() * k) / 2. - rect.x0 * k, (h - rect.h() * k) / 2. - rect.y0 * k)
}

/// The nearest place to x, y where a card that size covers nothing that is already on the board.
pub fn clear_spot(pos: &HashMap<i64, Pos>, x: f64, y: f64, w: f64, h: f64) -> (f64, f64) {
    let free = |px: f64, py: f64| !pos.values().any(|p| px < p.x + CW + 20. && px + w + 20. > p.x && py < p.y + p.h + 20. && py + h + 20. > p.y);
    for ring in 0..60i32 {
        let mut best: Option<(f64, f64, f64)> = None;
        for i in -ring..=ring {
            for (dx, dy) in [(i, -ring), (i, ring), (-ring, i), (ring, i)] {
                let far = f64::from(dx).hypot(f64::from(dy));
                let (px, py) = (x + f64::from(dx) * 40., y + f64::from(dy) * 40.);
                if best.is_none_or(|b| far < b.2) && free(px, py) {
                    best = Some((px, py, far));
                }
            }
        }
        if let Some((px, py, _)) = best {
            return (round(px), round(py));
        }
    }
    (round(x), round(y))
}
