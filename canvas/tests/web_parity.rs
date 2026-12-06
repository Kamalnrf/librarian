//! Checks the canvas's rules against what the relay's web page works out for the same boards, views
//! and files. `web-parity.json` is written from the page's own code by `web-parity.mjs`.

use std::collections::HashMap;

use librarian_canvas::{
    kinds::Kind,
    layout::{Kept, Layout, Mode, Pos, Rect, Thing, Win, extent, fit, spots},
    room::{Open, cuts, pushed, reach, unpush},
    text::{self, Tone},
    view::{self, Frame, View},
};
use serde_json::Value;

fn cases(name: &str) -> Vec<Value> {
    let all: Value = serde_json::from_str(include_str!("web-parity.json")).expect("web-parity.json is JSON");
    all[name].as_array().expect("a list of cases").clone()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("{v} is not a number"))
}

fn nums(v: &Value) -> Vec<f64> {
    v.as_array().expect("a list of numbers").iter().map(f).collect()
}

/// Equal but for the last digits, which reading a number back from text can change.
#[track_caller]
fn near(got: &[f64], want: &[f64], what: &str) {
    assert!(got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() <= 1e-9 * (1. + b.abs())), "{what}: got {got:?}, the page has {want:?}");
}

fn win(v: &Value) -> Win {
    let n = nums(v);
    Win { w: n[0], h: n[1] }
}

fn things(v: &Value) -> Vec<Thing> {
    let thing = |t: &Value| Thing {
        id: t["id"].as_i64().unwrap(),
        folder: t["kind"] == "folder",
        name: t["name"].as_str().unwrap().into(),
        mtime: t["mtime"].as_i64().unwrap(),
        at: t["x"].as_f64().zip(t["y"].as_f64()),
        ratio: f(&t["ratio"]),
    };
    v.as_array().unwrap().iter().map(thing).collect()
}

fn pos_of(v: &Value) -> HashMap<i64, Pos> {
    let pos = |p: &Value| Pos { x: f(&p[0]), y: f(&p[1]), h: f(&p[2]), ph: f(&p[3]), loose: p[4].as_bool().unwrap() };
    v.as_object().unwrap().iter().map(|(id, p)| (id.parse().unwrap(), pos(p))).collect()
}

fn sides(r: Rect) -> [f64; 4] {
    [r.x0, r.y0, r.x1, r.y1]
}

fn rect_of(v: &Value) -> Rect {
    let n = nums(v);
    Rect { x0: n[0], y0: n[1], x1: n[2], y1: n[3] }
}

fn pair(v: &Value) -> Option<(f64, f64)> {
    v.as_array().map(|at| (f(&at[0]), f(&at[1])))
}

#[test]
fn a_board_is_laid_out_as_the_page_lays_it_out() {
    for (n, case) in cases("layouts").iter().enumerate() {
        let (own, extra) = (things(&case["own"]), things(&case["extra"]));
        let mode = match case["mode"].as_str() {
            Some("raw") => Mode::Raw,
            Some("columns") => Mode::Columns,
            _ => Mode::Placed,
        };
        // One board shown in several windows in turn: it keeps its columns while it can.
        let mut kept = Kept::new();
        for step in case["steps"].as_array().unwrap() {
            let what = format!("board {n} ({mode:?}) in a window of {}", step["win"]);
            let laid = spots(&own, &extra, 7, mode, win(&step["win"]), &mut kept);
            let want = pos_of(&step["pos"]);
            assert_eq!(laid.pos.len(), want.len(), "{what}");
            for (id, p) in &want {
                let got = laid.pos.get(id).unwrap_or_else(|| panic!("{what}: nothing for {id}"));
                near(&[got.x, got.y, got.h, got.ph], &[p.x, p.y, p.h, p.ph], &format!("{what}, thing {id}"));
                assert_eq!(got.loose, p.loose, "{what}, thing {id}");
            }
            near(&sides(laid.rect), &nums(&step["rect"]), &what);
            assert_eq!(laid.loose_at, pair(&step["loose"]), "{what}");
            assert_eq!(laid.arranged, step["arranged"], "{what}");
        }
    }
}

#[test]
fn an_open_folder_moves_what_the_page_moves() {
    for (n, case) in cases("rooms").iter().enumerate() {
        let pos = pos_of(&case["pos"]);
        let layout = Layout { rect: extent(pos.values()), pos, loose_at: pair(&case["loose"]), arranged: false };
        let open: Vec<Open> = case["open"].as_array().unwrap().iter().map(|o| Open { id: o[0].as_i64().unwrap(), w: f(&o[1]), h: f(&o[2]) }).collect();
        let lines = cuts(&layout, &open);
        for point in case["points"].as_array().unwrap() {
            let at = nums(&point["at"]);
            let what = format!("board {n} with {open:?}, a thing at {at:?}");
            let (ox, oy) = pushed(&lines, at[0], at[1], at[2]);
            near(&[ox, oy], &nums(&point["pushed"]), &format!("{what} is moved by"));
            let (x, y) = unpush(&lines, at[0], at[1], at[2]);
            near(&[x, y], &nums(&point["unpush"]), &format!("{what} is saved at"));
        }
        near(&sides(reach(&layout, &open)), &nums(&case["reach"]), &format!("board {n} takes up"));
        let (k, x, y) = fit(layout.rect, 240., 185., 14., 0.42);
        near(&[k, x, y], &nums(&case["fit"]), &format!("board {n} drawn on its folder's card"));
    }
}

#[test]
fn the_view_is_where_the_page_puts_it() {
    let xyk = |v: View| [v.x, v.y, v.k];
    for (n, case) in cases("views").iter().enumerate() {
        let (rect, win) = (rect_of(&case["rect"]), win(&case["win"]));
        near(&xyk(view::fitted(rect, win, false)), &nums(&case["fitted"]), &format!("view {n} fitted"));
        near(&xyk(view::fitted(rect, win, true)), &nums(&case["all"]), &format!("view {n} of everything"));
        let at = nums(&case["at"]);
        let (x, y) = view::bound(rect, win, at[0], at[1], at[2]);
        near(&[x, y], &nums(&case["bound"]), &format!("view {n} kept at the board from {at:?}"));
    }
    for (n, case) in cases("reveals").iter().enumerate() {
        let (r, was, want) = (nums(&case["r"]), nums(&case["was"]), nums(&case["to"]));
        let was = View { x: was[0], y: was[1], k: was[2] };
        let to = view::reveal((r[0], r[1], r[2], r[3]), win(&case["win"]), was);
        // The page leaves the view alone when the folder is already in sight.
        let to = if view::same(was, to) { was } else { to };
        near(&xyk(to), &want, &format!("opening folder {n}"));
    }
}

#[test]
fn an_open_file_takes_the_box_the_page_gives_it() {
    let sides = |f: Frame| [f.left, f.top, f.w, f.h];
    for case in cases("geometry") {
        let kind = match case["kind"].as_str().unwrap() {
            "image" => Kind::Image,
            "video" => Kind::Video,
            "audio" => Kind::Audio,
            "pdf" => Kind::Pdf,
            "md" => Kind::Md,
            "table" => Kind::Table,
            "code" => Kind::Code,
            "text" => Kind::Text,
            _ => Kind::Other,
        };
        let what = format!("{kind:?} of shape {} in a window of {}", case["ratio"], case["win"]);
        let (stage, info) = view::geometry(kind, f(&case["ratio"]), win(&case["win"]));
        near(&sides(stage), &nums(&case["stage"]), &what);
        near(&sides(info), &nums(&case["info"]), &format!("what is known about a {what}"));
    }
}

#[test]
fn source_is_coloured_as_the_page_colours_it() {
    for case in cases("highlights") {
        let (lang, src) = (case["lang"].as_str().unwrap(), case["src"].as_str().unwrap());
        let letter = |tone: Tone| match tone {
            Tone::Comment => "c",
            Tone::String => "s",
            Tone::Key => "k",
            Tone::Number => "n",
            Tone::Word => "w",
        };
        let got: Vec<(usize, usize, &str)> = text::mode(lang).map(|mode| text::highlight(src, mode)).unwrap_or_default().into_iter().map(|(at, tone)| (at.start, at.end, letter(tone))).collect();
        let want: Vec<(usize, usize, &str)> = case["tones"].as_array().unwrap().iter().map(|t| (t[0].as_u64().unwrap() as usize, t[1].as_u64().unwrap() as usize, t[2].as_str().unwrap())).collect();
        // The first place the two part ways says more than both lists whole.
        let first = got.iter().zip(&want).position(|(a, b)| a != b).unwrap_or(got.len().min(want.len()));
        let shown = |list: &[(usize, usize, &str)]| list.get(first).map(|(a, b, tone)| format!("{tone} {:?}", &src[*a..*b]));
        assert!(got == want, "{lang}: part {first} is {:?} here and {:?} on the page", shown(&got), shown(&want));
    }
}

#[test]
fn a_line_of_markdown_is_read_as_the_page_reads_it() {
    for case in cases("inlines") {
        let said = case["text"].as_str().unwrap();
        let got: Vec<Value> = text::inline(said)
            .into_iter()
            .map(|s| serde_json::json!({ "text": s.text, "bold": s.bold, "italic": s.italic, "strike": s.strike, "code": s.code, "link": s.link, "image": s.image }))
            .collect();
        assert_eq!(Value::Array(got), case["spans"], "{said:?}");
    }
}

#[test]
fn a_table_is_read_as_the_page_reads_it() {
    for case in cases("tables") {
        let said = case["text"].as_str().unwrap();
        let (rows, more) = text::table(said, 6);
        assert_eq!(serde_json::json!(rows), case["rows"], "{said:?}");
        assert_eq!(more, case["more"], "{said:?}");
        assert_eq!(serde_json::json!(text::columns(&rows, 60)), case["numeric"], "{said:?}");
    }
    for case in cases("wholes") {
        let peek = case["peek"].as_str().unwrap();
        assert_eq!(text::whole(peek), case["whole"].as_str().unwrap());
    }
}
