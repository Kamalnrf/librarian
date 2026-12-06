//! The view: where the library's board sits in the window and how large it is drawn. There is one
//! view, whatever is open. And the box an open file takes.

use crate::{
    kinds::Kind,
    layout::{Rect, Win},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub k: f64,
}

/// Keeps a view from leaving the board behind: some of it always stays in the window.
pub fn bound(rect: Rect, win: Win, x: f64, y: f64, k: f64) -> (f64, f64) {
    let keep = (win.w * 0.3).min(150.);
    let within = |v: f64, lo: f64, hi: f64| hi.min(lo.max(v));
    (within(x, keep - rect.x1 * k, win.w - keep - rect.x0 * k), within(y, keep - rect.y1 * k, win.h - keep - rect.y0 * k))
}

/// The view that shows the library: everything when it is readable at that size, otherwise its top
/// left. `all` shows everything however small.
pub fn fitted(rect: Rect, win: Win, all: bool) -> View {
    let narrow = win.w < 760.;
    let side = (win.w * 0.05).clamp(14., 72.);
    let (top, bottom) = (56., 60.);
    let w = win.w - 2. * side;
    let h = win.h - top - bottom;
    let whole = (w / rect.w().max(1.)).min(h / rect.h().max(1.));
    let k = if all {
        whole.clamp(0.06, 1.4)
    } else if narrow {
        (w / rect.w().max(1.)).clamp(0.42, 1.)
    } else {
        whole.clamp(0.5, 1.)
    };
    View { k, x: side + ((w - rect.w() * k) / 2.).max(0.) - rect.x0 * k, y: top + ((h - rect.h() * k) * 0.3).max(0.) - rect.y0 * k }
}

/// A view drawn at size k that keeps the point cx, cy of the window over what it is over now.
pub fn zoom(rect: Rect, win: Win, at: View, cx: f64, cy: f64, k: f64) -> View {
    let least = fitted(rect, win, true).k * 0.85;
    let k = k.clamp(least.min(0.4), 3.);
    let (x, y) = bound(rect, win, cx - (cx - at.x) * k / at.k, cy - (cy - at.y) * k / at.k, k);
    View { x, y, k }
}

/// Opening a folder moves the view only as far as it takes to have all of the folder in sight:
/// clear of the path at the top, with room for the folder's name above it. `r` is where the folder
/// will be on the library's board: x, y, width, height.
pub fn reveal(r: (f64, f64, f64, f64), win: Win, was: View) -> View {
    let (left, right, top, bottom) = (20., 20., 82., 24.);
    let w = win.w - left - right;
    let h = win.h - top - bottom;
    let k = was.k.min(w / r.2).min(h / r.3);
    let within = |v: f64, lo: f64, hi: f64| hi.min(lo.max(v));
    // Drawn smaller, the middle of the window stays where it is.
    let x = within(win.w / 2. - (win.w / 2. - was.x) * k / was.k, left - r.0 * k, left + w - (r.0 + r.2) * k);
    let y = within(win.h / 2. - (win.h / 2. - was.y) * k / was.k, top - r.1 * k, top + h - (r.1 + r.3) * k);
    View { x, y, k }
}

pub fn same(a: View, b: View) -> bool {
    (a.x - b.x).abs() + (a.y - b.y).abs() < 1. && (a.k - b.k).abs() < 0.0005
}

/// A box in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub left: f64,
    pub top: f64,
    pub w: f64,
    pub h: f64,
}

/// Where an open file is drawn, and where what is known about it goes, beside it.
pub fn geometry(kind: Kind, ratio: f64, win: Win) -> (Frame, Frame) {
    let narrow = win.w < 760.;
    let pad = if narrow { 10. } else { (win.w * 0.04).clamp(24., 56.) };
    let iw = if narrow { win.w - 2. * pad } else { 272. };
    let w0 = if narrow { win.w - 2. * pad } else { win.w - iw - 2. * pad };
    let h0 = if narrow { crate::round(win.h * 0.56) } else { win.h - 2. * pad };
    let mut w = w0.min(match kind {
        Kind::Md | Kind::Text => 760.,
        Kind::Pdf => 860.,
        _ => 1040.,
    });
    let mut h = h0;
    match kind {
        Kind::Image | Kind::Video => {
            w = w0.min(h0 * ratio);
            h = w / ratio;
        }
        Kind::Audio | Kind::Other => {
            w = w0.min(460.);
            h = h0.min(280.);
        }
        _ => {}
    }
    let left = if narrow { pad } else { pad.max((win.w - w - iw) / 2.) };
    let top = if narrow { pad } else { (win.h - h) / 2. };
    let ih = if narrow { win.h - h - 3. * pad } else { (win.h - 2. * pad).min(h.max(440.)) };
    let info = if narrow {
        Frame { left: pad, top: top + h + pad, w: iw, h: ih }
    } else {
        Frame { left: left + w, top: (win.h - pad - ih).min(pad.max(top)), w: iw, h: ih }
    };
    (Frame { left, top, w, h }, info)
}
