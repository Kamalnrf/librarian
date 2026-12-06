//! The canvas as a window would use it: boards are shown, folders opened, cards dragged, and what
//! is to be drawn and what is to be told to the relay are checked against numbers worked out by hand.

use std::collections::HashMap;

use librarian_canvas::{
    layout::Win,
    model::{Folder, Item},
    scene::{Draw, Dropped, Hit, ROOT, Scene, Zone},
    view::Frame,
};

const WIN: Win = Win { w: 1440., h: 900. };

/// A Markdown file. Its cover is 240 by 300 and its card, name included, 330 high.
fn file(id: i64, name: &str, at: Option<(f64, f64)>) -> Item {
    Item {
        id,
        parent: Some(ROOT),
        name: name.into(),
        kind: "file".into(),
        size: 100,
        mtime: id,
        head: Some(id * 10),
        x: at.map(|at| at.0),
        y: at.map(|at| at.1),
        author: Some("kamal".into()),
        agent: false,
        mime: "text/markdown".into(),
        cover: "text".into(),
        peek: Some("# hi".into()),
        count: 0,
        inside: vec![],
        path: None,
        snippet: None,
    }
}

/// A folder. Its cover is 240 by 185 and its card 215 high.
fn folder(id: i64, name: &str, at: Option<(f64, f64)>, inside: Vec<Item>) -> Item {
    let inside: Vec<Item> = inside.into_iter().map(|it| Item { parent: Some(id), ..it }).collect();
    Item { kind: "folder".into(), mime: String::new(), cover: "none".into(), peek: None, head: None, count: inside.len() as i64, inside, ..file(id, name, at) }
}

fn library(items: Vec<Item>) -> Folder {
    Folder { folder: Item { path: Some("/".into()), ..folder(ROOT, "", None, vec![]) }, crumbs: vec![(ROOT, String::new())], items, inbox: None, files: 0, bytes: 0 }
}

fn shown(items: Vec<Item>) -> Scene {
    let mut scene = Scene::new(WIN);
    scene.adopt(ROOT, library(items));
    scene.relayout(false);
    rest(&mut scene);
    scene
}

/// Runs time on until nothing moves.
fn rest(scene: &mut Scene) {
    for _ in 0..3000 {
        if !scene.tick(1. / 60.) {
            return;
        }
    }
    panic!("something never came to rest");
}

fn wait(scene: &mut Scene, seconds: f64) {
    for _ in 0..(seconds * 60.).round() as usize {
        scene.tick(1. / 60.);
    }
}

/// Every card on the canvas with its board, and every open folder.
fn drawn(scene: &Scene) -> (HashMap<i64, (i64, Frame)>, HashMap<i64, Frame>) {
    fn walk(draws: &[Draw], cards: &mut HashMap<i64, (i64, Frame)>, sheets: &mut HashMap<i64, Frame>) {
        for draw in draws {
            match draw {
                Draw::Card(card) => drop(cards.insert(card.item.id, (card.board, card.cover))),
                Draw::Sheet(sheet) => {
                    sheets.insert(sheet.id, sheet.frame);
                    walk(&sheet.cards, cards, sheets);
                }
            }
        }
    }
    let (mut cards, mut sheets) = (HashMap::new(), HashMap::new());
    walk(&scene.draw(), &mut cards, &mut sheets);
    (cards, sheets)
}

#[track_caller]
fn near(got: Frame, want: (f64, f64, f64, f64), what: &str) {
    let close = |a: f64, b: f64| (a - b).abs() < 0.2;
    assert!(close(got.left, want.0) && close(got.top, want.1) && close(got.w, want.2) && close(got.h, want.3), "{what}: {got:?}, expected {want:?}");
}

fn middle(f: Frame) -> (f64, f64) {
    (f.left + f.w / 2., f.top + f.h / 2.)
}

fn six() -> Scene {
    shown((11..=16).map(|id| file(id, &format!("note {id}.md"), None)).collect())
}

/// A folder of three notes at the top left, a note beside it, one under it, one under that one's
/// neighbour, and one far off.
fn trip() -> Scene {
    let inside = vec![file(31, "one.md", None), file(32, "two.md", None), file(33, "three.md", None)];
    shown(vec![
        folder(20, "Trip", Some((0., 0.)), inside),
        file(21, "beside.md", Some((270., 0.))),
        file(22, "under.md", Some((0., 360.))),
        file(23, "corner.md", Some((270., 360.))),
        file(24, "far.md", Some((600., 600.))),
    ])
}

#[test]
fn a_board_nobody_arranged_is_columns_fitted_to_the_window() {
    let scene = six();
    // Six cards, each 330 high with 30 under it, make 2160; in a window 1.6 times as wide as high that is
    // √(1.6 · 2160 / 270) = 3.6, so four columns: 1050 wide and 690 high. It fits at full size,
    // centred between 72-point margins, three tenths of the spare height above it.
    let (cards, sheets) = drawn(&scene);
    assert_eq!(cards.len(), 6);
    assert!(sheets.is_empty());
    // Newest first: 16 leads, and 12 is the fifth, under it.
    near(cards[&16].1, (195., 84.2, 240., 300.), "the newest");
    near(cards[&13].1, (195. + 3. * 270., 84.2, 240., 300.), "the fourth");
    near(cards[&12].1, (195., 84.2 + 360., 240., 300.), "the fifth");
}

#[test]
fn the_library_stays_fitted_as_things_arrive_until_the_view_is_moved() {
    let arrive = |scene: &mut Scene| {
        scene.adopt(ROOT, library((11..=16).map(|id| file(id, &format!("note {id}.md"), None)).collect()));
        scene.relayout(false);
        rest(scene);
    };
    // One note first, then six: they are fitted as six are when they are there from the start.
    let mut scene = shown(vec![file(11, "note 11.md", None)]);
    arrive(&mut scene);
    near(drawn(&scene).0[&16].1, (195., 84.2, 240., 300.), "the newest, fitted with the rest");

    // One note alone is 240 by 330, centred in the 1296 by 784 between the margins: its left is
    // 72 + (1296 - 240) / 2 = 600 and its top 56 + (784 - 330) · 0.3 = 192.2. Moved 100 right by
    // hand, the view stays there, and the newest of six takes the first note's place.
    let mut scene = shown(vec![file(11, "note 11.md", None)]);
    let at = scene.grab();
    scene.pan_to(at.x + 100., at.y);
    arrive(&mut scene);
    near(drawn(&scene).0[&16].1, (700., 192.2, 240., 300.), "the newest, where the view was moved to");
}

#[test]
fn an_open_folder_makes_room_and_covers_nothing() {
    let mut scene = trip();
    let (before, _) = drawn(&scene);
    // 840 by 930 fits a window with 784 of height to give at 784 / 930.
    let k = 784. / 930.;
    near(before[&20].1, (72. + (1296. - 840. * k) / 2., 56., 240. * k, 185. * k), "the folder's card");

    assert!(scene.unfold(20, ROOT, None));
    assert_eq!(scene.way(), vec![20]);
    assert!(!scene.live(20), "it cannot be worked on until it has opened");
    rest(&mut scene);
    assert!(scene.live(20));

    // Three notes side by side are 780 by 330, and there are 38 around them: 856 by 406.
    let (cards, sheets) = drawn(&scene);
    let sheet = sheets[&20];
    near(sheet, (before[&20].1.left, 82., 856. * k, 406. * k), "the open folder");
    // The view moved down 26, to clear the path and the folder's name. Nothing else moved it.
    let moved = |id: i64| (cards[&id].1.left - before[&id].1.left, cards[&id].1.top - before[&id].1.top - 26.);
    let close = |got: (f64, f64), want: (f64, f64)| (got.0 - want.0).abs() < 0.2 && (got.1 - want.1).abs() < 0.2;
    // What began to its right goes right by 856 − 240, and what was under it goes down by 406 − 215.
    assert!(close(moved(21), (616. * k, 0.)), "beside it: {:?}", moved(21));
    assert!(close(moved(22), (0., 191. * k)), "under it: {:?}", moved(22));
    assert!(close(moved(23), (616. * k, 0.)), "beside what is under it: {:?}", moved(23));
    assert!(close(moved(24), (616. * k, 0.)), "far off: {:?}", moved(24));
    // What is in it is at its real size, 38 in from the corner, in the order its card showed it.
    assert_eq!(cards[&33].0, 20);
    near(cards[&33].1, (sheet.left + 38. * k, sheet.top + 38. * k, 240. * k, 300. * k), "the newest inside");
    near(cards[&31].1, (sheet.left + (38. + 540.) * k, sheet.top + 38. * k, 240. * k, 300. * k), "the oldest inside");

    // Nothing on the library's board is under the folder or under anything else.
    let name = 30. * k;
    let mut boxes: Vec<(i64, Frame)> = [21, 22, 23, 24].iter().map(|id| (*id, Frame { h: cards[id].1.h + name, ..cards[id].1 })).collect();
    boxes.push((20, sheet));
    for (a, fa) in &boxes {
        for (b, fb) in &boxes {
            let apart = fa.left + fa.w <= fb.left + 0.01 || fb.left + fb.w <= fa.left + 0.01 || fa.top + fa.h <= fb.top + 0.01 || fb.top + fb.h <= fa.top + 0.01;
            assert!(a == b || apart, "{a} at {fa:?} is over {b} at {fb:?}");
        }
    }

    // Closed, everything is back where it was, the view too.
    scene.fold(20);
    assert!(scene.way().is_empty());
    rest(&mut scene);
    let (after, sheets) = drawn(&scene);
    assert!(sheets.is_empty() && scene.board(20).is_none());
    for id in [20, 21, 22, 23, 24] {
        let was = before[&id].1;
        near(after[&id].1, (was.left, was.top, was.w, was.h), "after closing");
    }
}

#[test]
fn a_card_let_go_over_the_board_stays_there_and_the_rest_keep_their_places() {
    let mut scene = six();
    let (cards, _) = drawn(&scene);
    let (x, y) = middle(cards[&16].1);
    assert!(scene.start_drag(ROOT, 16, x, y));
    scene.move_drag(900., 700., &[]);
    assert_eq!(scene.drag_says(), None);
    // The board begins at 195, 84.2 and the card is held 120, 150 from its corner:
    // 900 − 195 − 120 = 585 and 700 − 84.2 − 150 = 465.8.
    let dropped = scene.end_drag(false);
    let places = vec![(11, 270., 360.), (12, 0., 360.), (13, 810., 0.), (14, 540., 0.), (15, 270., 0.), (16, 585., 466.)];
    assert_eq!(dropped, Dropped::Placed { places, moved: None });
    rest(&mut scene);
    let (cards, _) = drawn(&scene);
    near(cards[&16].1, (195. + 585., 84.2 + 466., 240., 300.), "where it was let go");
    near(cards[&15].1, (195. + 270., 84.2, 240., 300.), "its neighbour");
    assert!(scene.ghost().is_none(), "the copy that followed the pointer is gone");
    // The board is arranged now, so the next move says only what moved.
    let (x, y) = middle(cards[&15].1);
    scene.start_drag(ROOT, 15, x, y);
    scene.move_drag(x + 10., y + 20., &[]);
    assert_eq!(scene.end_drag(false), Dropped::Placed { places: vec![(15, 280., 20.)], moved: None });
}

#[test]
fn a_folder_takes_a_card_at_once_and_a_file_only_when_it_rests_there() {
    let mut scene = trip();
    let (cards, _) = drawn(&scene);
    let from = middle(cards[&21].1);

    scene.start_drag(ROOT, 21, from.0, from.1);
    let (x, y) = middle(cards[&20].1);
    scene.move_drag(x, y, &[]);
    assert_eq!(scene.drag_says().as_deref(), Some("put in Trip"));
    assert_eq!(scene.end_drag(false), Dropped::Into { id: 21, parent: 20, said: "Put beside.md in Trip.".into() });
    rest(&mut scene);

    scene.start_drag(ROOT, 21, from.0, from.1);
    let (x, y) = middle(cards[&22].1);
    scene.move_drag(x, y, &[]);
    wait(&mut scene, 0.4);
    assert_eq!(scene.drag_says(), None, "passing over a file does nothing");
    wait(&mut scene, 0.2);
    assert_eq!(scene.drag_says().as_deref(), Some("new folder with under.md"));
    // The board was arranged by hand, so no places need keeping. The folder goes where the file was.
    match scene.end_drag(false) {
        Dropped::Pair { board: ROOT, places, at: (0., 360.), children: [22, 21], .. } => assert!(places.is_empty()),
        other => panic!("{other:?}"),
    }
    rest(&mut scene);

    // Let go of after Escape, it goes back and nothing is told to the relay.
    scene.start_drag(ROOT, 21, from.0, from.1);
    scene.move_drag(1000., 800., &[]);
    assert_eq!(scene.end_drag(true), Dropped::Nothing);
    rest(&mut scene);
    let was = cards[&21].1;
    near(drawn(&scene).0[&21].1, (was.left, was.top, was.w, was.h), "back where it was");
}

#[test]
fn a_part_of_the_path_takes_a_card_out_of_an_open_folder() {
    let mut scene = trip();
    scene.unfold(20, ROOT, None);
    rest(&mut scene);
    let (cards, sheets) = drawn(&scene);
    let (x, y) = middle(cards[&32].1);
    assert_eq!(scene.hit(x, y), Hit::Card { board: 20, id: 32, name: false });
    assert!(scene.start_drag(20, 32, x, y));
    let crumb = Frame { left: 20., top: 14., w: 70., h: 32. };
    scene.move_drag(40., 30., &[(ROOT, crumb, "the library".into())]);
    assert_eq!(scene.drag_crumb(), Some(ROOT));
    assert_eq!(scene.drag_says().as_deref(), Some("move to the library"));
    assert_eq!(scene.end_drag(false), Dropped::Into { id: 32, parent: ROOT, said: "Moved two.md to the library.".into() });
    rest(&mut scene);

    // Dragged from the open folder onto the library's board beside it, it is on that board, there.
    let (x, y) = middle(cards[&31].1);
    scene.start_drag(20, 31, x, y);
    let sheet = sheets[&20];
    let to = (sheet.left + 100., sheet.top + sheet.h + 500.);
    assert_eq!(scene.hit(to.0, to.1), Hit::Board(ROOT));
    scene.move_drag(to.0, to.1, &[]);
    match scene.end_drag(false) {
        Dropped::Placed { places, moved: Some((31, ROOT, x, y)) } => {
            assert!(places.is_empty());
            // The pointer is 100 right of the folder's corner and 500 below its foot, on a board
            // drawn at 784 / 930, holding the card by its middle. The room the folder made, 191
            // of height, is not part of the board.
            let k: f64 = 784. / 930.;
            let want = (f64::round(100. / k - 120.), f64::round((406. * k + 500.) / k - 150. - 191.));
            assert_eq!((x, y), want);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(scene.items(ROOT).iter().filter(|it| it.id == 31).count(), 1);
    assert!(scene.items(20).iter().all(|it| it.id != 31));
}

#[test]
fn what_is_under_the_pointer_decides_where_dropped_files_go() {
    let mut scene = trip();
    let (cards, _) = drawn(&scene);
    let card = cards[&20].1;
    assert_eq!(scene.hit(card.left + 5., card.top + card.h + 5.), Hit::Card { board: ROOT, id: 20, name: true });
    let (x, y) = middle(card);
    assert!(matches!(scene.drop_zone(x, y), Some(Zone { into: 20, at: None, ref path, .. }) if path == "/Trip"));
    // Beside everything they go on the board, with the middle of the first under the pointer.
    let k = 784. / 930.;
    let zone = scene.drop_zone(1300., 100.).expect("somewhere to drop");
    let (bx, by) = (card.left, 56.);
    assert_eq!((zone.into, zone.path.as_str()), (ROOT, "/"));
    let (_, zx, zy) = zone.at.expect("a place on the board");
    assert!((zx - ((1300. - bx) / k - 120.)).abs() < 0.01 && (zy - ((100. - by) / k - 70.)).abs() < 0.01, "{zx}, {zy}");

    // Over an open folder they go into it.
    scene.unfold(20, ROOT, None);
    rest(&mut scene);
    let (_, sheets) = drawn(&scene);
    let sheet = sheets[&20];
    let empty = (sheet.left + sheet.w - 10., sheet.top + sheet.h - 10.);
    assert_eq!(scene.hit(empty.0, empty.1), Hit::Board(20));
    assert!(matches!(scene.drop_zone(empty.0, empty.1), Some(Zone { into: 20, at: Some((20, ..)), .. })));
    assert_eq!(scene.hit(sheet.left + 10., sheet.top - 10.), Hit::SheetName(20));
    // A click beside what is on the library's board closes it.
    assert!(scene.fold_on(ROOT));
    assert!(!scene.fold_on(ROOT));
}

#[test]
fn going_somewhere_opens_the_way_there_and_closes_the_rest() {
    let deep = folder(40, "Receipts", None, vec![file(41, "hotel.md", None)]);
    let mut scene = shown(vec![folder(20, "Trip", None, vec![deep, file(31, "one.md", None)]), folder(50, "Work", None, vec![file(51, "plan.md", None)])]);
    assert!(scene.go(&[20, 40], HashMap::new()));
    assert_eq!((scene.way(), scene.top()), (vec![20, 40], 40));
    rest(&mut scene);
    let (cards, sheets) = drawn(&scene);
    assert_eq!(cards[&41].0, 40);
    let (outer, inner) = (sheets[&20], sheets[&40]);
    assert!(inner.left >= outer.left && inner.top >= outer.top && inner.left + inner.w <= outer.left + outer.w + 0.01 && inner.top + inner.h <= outer.top + outer.h + 0.01, "{inner:?} is not inside {outer:?}");
    assert_eq!(scene.path_of(40, scene.find(40, 41).unwrap()), "/Trip/Receipts/hotel.md");

    // Elsewhere: both close as the other opens.
    assert!(scene.go(&[50], HashMap::new()));
    assert_eq!(scene.way(), vec![50]);
    rest(&mut scene);
    assert!(scene.board(20).is_none() && scene.board(40).is_none());
    assert!(scene.go(&[], HashMap::new()));
    rest(&mut scene);
    assert_eq!(scene.open(), vec![ROOT]);
}

#[test]
fn without_motion_everything_is_where_it_is_going_at_once() {
    let mut scene = Scene::new(WIN);
    scene.motion = false;
    scene.adopt(ROOT, library(vec![folder(20, "Trip", Some((0., 0.)), vec![file(31, "one.md", None)]), file(21, "beside.md", Some((270., 0.)))]));
    scene.relayout(false);
    scene.unfold(20, ROOT, None);
    assert!(!scene.tick(1. / 60.), "one frame is enough");
    assert!(scene.live(20));
    let (_, sheets) = drawn(&scene);
    // One note and 38 around it would be 316 wide; an open folder is never under 480.
    assert!((sheets[&20].w / sheets[&20].h - 480. / 406.).abs() < 0.001, "{:?}", sheets[&20]);
}
