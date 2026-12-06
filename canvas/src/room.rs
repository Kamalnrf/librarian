//! Making room. An open folder is larger than its card. What is to the right of the card moves
//! right by the difference, and what is under the card moves down by it. The rest of the board
//! stays where it is. Nothing is covered, and things that did not overlap do not come to. Where
//! things are saved does not change; this is only how the board is drawn meanwhile.

use std::collections::HashMap;

use crate::layout::{CW, Layout, Pos, Rect};

/// The room around what is in an open folder. Its name is above its corner, outside it.
pub const PAD: f64 = 38.;
/// The least an open folder takes: wide enough that what it moves right clears what it moves down.
pub const ROOM: (f64, f64) = (2. * CW, 280.);

/// A folder that is open on a board, and how large it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Open {
    pub id: i64,
    pub w: f64,
    pub h: f64,
}

/// The lines that decide what an open folder moves. A thing that starts right of `cx` and is not
/// wholly above `top` goes right. A thing that starts left of `cx`, below `cy`, and is not wholly
/// left of `left` goes down. `top` and `left` reach as far as the things that move do, so nothing
/// that moves is carried into something that stays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub cx: f64,
    pub cy: f64,
    pub top: f64,
    pub left: f64,
    pub h0: f64,
}

pub fn cut_of(pos: &HashMap<i64, Pos>, id: i64) -> Option<Cut> {
    let at = pos.get(&id)?;
    let mut c = Cut { cx: at.x + CW, cy: at.y + at.h, top: at.y, left: at.x, h0: at.h };
    loop {
        let mut again = false;
        for (other, p) in pos {
            if *other == id {
                continue;
            }
            if p.x >= c.cx && p.y < c.top && p.y + p.h > c.top {
                (c.top, again) = (p.y, true);
            }
            if p.x < c.cx && p.y >= c.cy && p.x < c.left && p.x + CW > c.left {
                (c.left, again) = (p.x, true);
            }
        }
        if !again {
            return Some(c);
        }
    }
}

pub fn room_for(r: Rect) -> (f64, f64) {
    (ROOM.0.max(r.w() + 2. * PAD), ROOM.1.max(r.h() + 2. * PAD))
}

/// The lines of every folder open on a board, worked out once for everything that is asked of them.
pub fn cuts(layout: &Layout, open: &[Open]) -> Vec<(Cut, Open)> {
    open.iter().filter_map(|o| cut_of(&layout.pos, o.id).map(|c| (c, *o))).collect()
}

/// How far a thing of height h that is at x, y on a board is moved by the folders open on it.
pub fn pushed(cuts: &[(Cut, Open)], x: f64, y: f64, h: f64) -> (f64, f64) {
    let (mut ox, mut oy) = (0., 0.);
    for (c, o) in cuts {
        if x >= c.cx {
            if y + h > c.top {
                ox += (o.w - CW).max(0.);
            }
        } else if y >= c.cy && x + CW > c.left {
            oy += (o.h - c.h0).max(0.);
        }
    }
    (ox, oy)
}

/// The other way: the place to save for a thing let go at a point on the board as it is drawn. A
/// point in the room made for an open folder is not a place on the board, so it goes to the nearer
/// side of that room.
pub fn unpush(cuts: &[(Cut, Open)], mut x: f64, mut y: f64, h: f64) -> (f64, f64) {
    for (c, o) in cuts {
        let dw = (o.w - CW).max(0.);
        let dh = (o.h - c.h0).max(0.);
        if x >= c.cx && y + h > c.top {
            if x >= c.cx + dw {
                x -= dw;
            } else {
                x = if x - c.cx < dw / 2. { c.cx - 1. } else { c.cx };
            }
        }
        if x < c.cx && x + CW > c.left {
            if y >= c.cy + dh {
                y -= dh;
            } else if y >= c.cy {
                y = if y - c.cy < dh / 2. { c.cy - 1. } else { c.cy };
            }
        }
    }
    (x, y)
}

/// What a board takes up as it is drawn, open folders and the room made for them included.
pub fn reach(layout: &Layout, open: &[Open]) -> Rect {
    let cuts = cuts(layout, open);
    let mut r = Rect { x0: f64::INFINITY, y0: f64::INFINITY, x1: f64::NEG_INFINITY, y1: f64::NEG_INFINITY };
    for (id, p) in &layout.pos {
        let (ox, oy) = pushed(&cuts, p.x, p.y, p.h);
        let (w, h) = open.iter().find(|o| o.id == *id).map_or((0., 0.), |o| (o.w, o.h));
        r = Rect { x0: r.x0.min(p.x + ox), y0: r.y0.min(p.y + oy), x1: r.x1.max(p.x + ox + CW.max(w)), y1: r.y1.max(p.y + oy + p.h.max(h)) };
    }
    if !r.x0.is_finite() {
        r = Rect::default();
    }
    if let Some((_, y)) = layout.loose_at {
        r.y0 = r.y0.min(y);
    }
    r
}
