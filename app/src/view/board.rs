//! The canvas: every card and open folder where the scene has it, and what the pointer does there.

use std::time::Instant;

use gpui::{AnyElement, Context, CursorStyle, Div, DragMoveEvent, ExternalPaths, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, ScrollWheelEvent, Window, div, prelude::*, px};
use librarian_canvas::{
    kinds::{Kind, kind_of},
    layout::CAP,
    model::Item,
    scene::{Draw, Hit, ROOT, Sheet, Shown},
    spring::{self, Body, Step},
    view::Frame,
};
use serde_json::json;

use super::{
    Library, Mode, Naming, Press, button,
    draw::{self, How, Look},
    place_of, xy,
};
use crate::theme::Theme;

/// How far the pointer moves with the button down before that is more than a click.
const SLOP: f64 = 5.;
/// How far down the window the Mac's title bar reaches.
const TITLE_BAR: f64 = 28.;

impl Library {
    /// The name under a cover, drawn `k` times its size. `board` is the board the card is on; the
    /// copy that follows the pointer is on none.
    fn caption(&self, it: &Item, board: Option<i64>, k: f32, th: &Theme) -> Div {
        let cap = div().h(px(CAP as f32 * k)).pt(px(8. * k)).px(px(2. * k)).flex().items_start().gap(px(6. * k)).text_size(px(13. * k)).line_height(px(18. * k)).text_color(th.text);
        if board.is_some_and(|board| self.naming == Some(Naming::Card(board, it.id))) {
            let field = div().flex_1().min_w_0().h(px(20. * k)).mx(px(-4. * k)).px(px(4. * k)).rounded(px(4. * k)).bg(th.page).text_color(th.ink).shadow(th.ring()).occlude();
            return cap.child(field.child(self.rename.clone()));
        }
        let deleted = board == Some(ROOT) && self.scene.deleted();
        // A folder says how many things are in it, and something deleted where it was.
        let more = if deleted { place_of(it) } else if it.is_folder() { it.count.to_string() } else { String::new() };
        let dot = (!deleted && self.unseen(it)).then(|| div().flex_none().mt(px(6. * k)).size(px(7. * k)).rounded_full().bg(th.accent));
        cap.children(dot).child(div().min_w_0().truncate().child(it.name.clone())).when(!more.is_empty(), |cap| cap.child(div().flex_none().max_w(px(140. * k)).truncate().text_color(th.dim).child(more)))
    }

    fn card(&self, c: &Shown, origin: (f64, f64), look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        let th = look.th;
        let win = self.scene.win;
        let k = c.k as f32;
        let (w, h) = (c.cover.w as f32, c.cover.h as f32);
        // What is out of the window is not drawn.
        if c.cover.left + c.cover.w < -60. || c.cover.top + c.cover.h + CAP * c.k < -60. || c.cover.left > win.w + 60. || c.cover.top > win.h + 60. {
            return None;
        }
        let it = c.item;
        let deleted = c.board == ROOT && self.scene.deleted();
        let busy = self.press.as_ref().is_some_and(|press| !matches!(press.mode, Mode::Still));
        // A file's card comes up a little under the pointer. A folder's only darkens.
        let lift = if busy { 0. } else { self.lifts.get(&(c.board, it.id)).map_or(0., |lift| lift.x(0).clamp(0., 1.)) as f32 };
        let rise = if c.kind == Kind::Folder { 0. } else { 2. * k * lift };
        let cover = match c.hidden {
            true => div().flex_none().w(px(w)).h(px(h)),
            false => {
                let inside: Vec<(&Item, Kind, Frame)> = c.inside.iter().map(|t| (t.item, t.kind, Frame { left: t.frame.left - c.cover.left, top: t.frame.top - c.cover.top, ..t.frame })).collect();
                draw::cover(it, c.kind, w, h, k, &inside, look, How { up: lift > 0.5, carried: false, target: c.target })
            }
        };
        let restore = deleted.then(|| {
            let id = it.id;
            let name = it.name.clone();
            button(("restore", id as usize))
                .absolute()
                .left(px(8. * k))
                .top(px(8. * k))
                .px(px(10. * k))
                .py(px(3. * k))
                .rounded_full()
                .bg(th.ink)
                .text_color(th.paper)
                .text_size(px(12. * k))
                .line_height(px(16. * k))
                .child("Restore")
                .on_click(cx.listener(move |this, _, _, cx| {
                    let said = format!("Brought back {name}.");
                    this.act(cx, Some(said), None, move |client| client.post("/api/restore", &json!({ "id": id })));
                }))
        });
        let card = div()
            .absolute()
            .left(px((c.cover.left - origin.0) as f32))
            .top(px((c.cover.top - origin.1) as f32 - rise))
            .w(px(w))
            .opacity(c.opacity as f32)
            .when(!busy && !deleted, |card| card.cursor_pointer())
            // What was deleted is faded under a wash of the card's own colour, which leaves its edge and shadow as they are.
            .child(cover.when(deleted && c.kind != Kind::Folder, |cover| cover.child(div().absolute().left_0().top_0().size_full().rounded(px(10. * k)).bg(th.page.opacity(0.55)))))
            .when(c.name > 0.01, |card| card.child(self.caption(it, Some(c.board), k, th).opacity(c.name as f32)))
            .children(restore);
        Some(card.into_any_element())
    }

    /// An open folder: a clearing on the board its card is on, with its name above its corner.
    fn sheet(&self, s: &Sheet, origin: (f64, f64), look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let th = look.th;
        let f = s.frame;
        let inner = self.draws(&s.cards, (f.left, f.top), look, cx);
        let empty = (s.count == 0 && s.live).then(|| div().absolute().left_0().top_0().size_full().flex().items_center().justify_center().text_color(th.dim).text_size(px(15. * s.k as f32)).child("Nothing in here yet. Drop files in."));
        let frame = div().absolute().left_0().top_0().size_full().rounded(px(s.radius as f32)).bg(th.tint).overflow_hidden().children(empty).children(inner);
        // The name stays large enough to read however small the board is drawn.
        let k = s.k.max(0.85) as f32;
        let solid = ((s.p * 2. - 1.) as f32).clamp(0., 1.);
        let head = (!self.scene.far() && solid > 0.).then(|| {
            let name = match self.naming == Some(Naming::Sheet(s.id)) {
                true => div().w(px(220. * k)).h(px(20. * k)).mx(px(-4. * k)).px(px(4. * k)).rounded(px(4. * k)).bg(th.page).text_color(th.ink).shadow(th.ring()).occlude().child(self.rename.clone()),
                false => div().font_weight(FontWeight::MEDIUM).text_color(th.ink).when(s.live, |name| name.cursor(CursorStyle::IBeam)).child(s.name.to_string()),
            };
            div()
                .absolute()
                .left(px(6. * k))
                .top(px(-25. * k))
                .h(px(25. * k))
                .flex()
                .items_start()
                .gap(px(7. * k))
                .whitespace_nowrap()
                .text_size(px(13. * k))
                .line_height(px(18. * k))
                .opacity(solid)
                .child(name)
                .child(div().text_color(th.dim).child(s.count.to_string()))
        });
        div().absolute().left(px((f.left - origin.0) as f32)).top(px((f.top - origin.1) as f32)).w(px(f.w as f32)).h(px(f.h as f32)).child(frame).children(head).into_any_element()
    }

    fn draws(&self, draws: &[Draw], origin: (f64, f64), look: &Look, cx: &mut Context<Self>) -> Vec<AnyElement> {
        draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Card(card) => self.card(card, origin, look, cx),
                Draw::Sheet(sheet) => Some(self.sheet(sheet, origin, look, cx)),
            })
            .collect()
    }

    pub(super) fn stage(&self, th: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let look = Look { th, covers: &self.covers, docs: &self.docs };
        let cards = self.draws(&self.scene.draw(), (0., 0.), &look, cx);
        let none = (self.scene.ready() && self.scene.items(ROOT).is_empty()).then(|| {
            let said = if self.scene.deleted() { "Nothing has been deleted." } else { "Nothing here yet. Drop anything in: photos, PDFs, notes, tables, code." };
            div().absolute().left_0().top_0().size_full().flex().items_center().justify_center().px(px(24.)).text_size(px(15.)).line_height(px(22.)).text_color(th.dim).child(said)
        });
        // Where files held over the window would go: a folder's card, or a board.
        let outline = self.dropping.as_ref().map(|zone| {
            let f = zone.frame;
            let at = |inset: f64| div().absolute().left(px((f.left + inset) as f32)).top(px((f.top + inset) as f32)).w(px((f.w - 2. * inset).max(1.) as f32)).h(px((f.h - 2. * inset).max(1.) as f32)).border_color(th.accent);
            match zone.at {
                None => at(-4.).border_2().rounded(px(20. * (f.w / 240.) as f32 + 4.)),
                Some(_) => at(10.).border_1().border_dashed().rounded(px(18.)).flex().items_end().justify_center().pb(px(22.)).text_color(th.accent).child("Drop to add here"),
            }
        });
        let panning = self.press.as_ref().is_some_and(|press| matches!(press.mode, Mode::Pan(..)));
        div()
            .id("stage")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .overflow_hidden()
            .when(panning, |stage| stage.cursor(CursorStyle::ClosedHand))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::pressed))
            .on_scroll_wheel(cx.listener(Self::wheeled))
            .on_drag_move::<ExternalPaths>(cx.listener(|this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                let (x, y) = xy(event.event.position);
                let zone = this.scene.drop_zone(x, y);
                if zone != this.dropping {
                    this.dropping = zone;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                let (x, y) = xy(window.mouse_position());
                this.dropping = None;
                match this.scene.drop_zone(x, y) {
                    Some(zone) => this.add(paths.paths().to_vec(), zone, cx),
                    None => this.say("Bring a deleted thing back to add to it. Nothing is added to what was deleted.", None, cx),
                }
            }))
            .children(cards)
            .children(none)
            .children(outline)
            .into_any_element()
    }

    /// The copy of a card that follows the pointer, over everything else.
    pub(super) fn ghost_layer(&self, th: &Theme) -> Option<AnyElement> {
        let (it, f, k, solid) = self.scene.ghost()?;
        let look = Look { th, covers: &self.covers, docs: &self.docs };
        let thumbs = self.scene.ghost_inside();
        let inside: Vec<(&Item, Kind, Frame)> = thumbs.iter().map(|t| (t.item, t.kind, t.frame)).collect();
        let k = k as f32;
        let cover = draw::cover(it, kind_of(it), f.w as f32, f.h as f32, k, &inside, &look, How { up: false, carried: true, target: false });
        // What letting go here would do.
        let says = self.scene.drag_says().map(|says| {
            div().mt(px(8.)).flex().child(div().flex_none().px(px(10.)).py(px(2.)).rounded_full().bg(th.accent).text_color(gpui::white()).text_size(px(12.)).line_height(px(18.)).whitespace_nowrap().child(says))
        });
        let ghost = div().absolute().left(px(f.left as f32)).top(px(f.top as f32)).w(px(f.w as f32)).opacity(solid as f32).cursor(CursorStyle::ClosedHand).child(cover).child(self.caption(it, None, k, th)).children(says);
        Some(ghost.into_any_element())
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = xy(event.position);
        // The top of the canvas lies over the Mac's own title bar, which moves the window when it
        // is dragged. A press there is the title bar's, so a double-click does what the system is
        // set to do, zooming the window unless set otherwise, and does not also fold what is open.
        if cfg!(target_os = "macos") && y < TITLE_BAR && !window.is_fullscreen() {
            if event.click_count == 2 {
                window.titlebar_double_click();
            }
            return;
        }
        // Clicking anywhere else keeps the name that was typed.
        self.finish_naming(true, window, cx);
        if !self.focus.is_focused(window) {
            window.focus(&self.focus);
        }
        self.scene.touch();
        self.press = Some(Press { at: (x, y), hit: self.scene.hit(x, y), mode: Mode::Still, trail: vec![] });
        cx.notify();
    }

    /// Two fingers, or the wheel, move the view. With ⌘ or control held they change its size, about
    /// the pointer.
    fn wheeled(&mut self, event: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let moved = event.delta.pixel_delta(px(32.));
        let (mut dx, mut dy) = xy(moved);
        let (x, y) = xy(event.position);
        let view = self.scene.view();
        if event.modifiers.platform || event.modifiers.control {
            self.scene.zoom_to(x, y, view.k * (dy * 0.01).exp(), false);
        } else {
            if event.modifiers.shift && dx == 0. {
                (dx, dy) = (dy, 0.);
            }
            self.scene.pan_to(view.x + dx, view.y + dy);
        }
        cx.notify();
    }

    fn hover_on(&mut self, over: Option<(i64, i64)>, cx: &mut Context<Self>) {
        if over == self.hover {
            return;
        }
        if let Some(lift) = self.hover.take().and_then(|was| self.lifts.get_mut(&was)) {
            lift.aim(&[(0, 0.)]);
        }
        if let Some(now) = over {
            self.lifts.entry(now).or_insert_with(|| Body::new([0.], spring::OPEN).fine(0, 0.01)).aim(&[(0, 1.)]);
        }
        self.hover = over;
        cx.notify();
    }

    /// Moves the cards that are coming up under the pointer, or going back down, on by `dt` seconds.
    pub(super) fn tick_lifts(&mut self, dt: f64) -> bool {
        let motion = self.scene.motion;
        let mut moving = false;
        self.lifts.retain(|_, lift| {
            moving |= lift.step(dt, motion) == Step::Moving;
            lift.live() || lift.x(0) > 0.001
        });
        moving
    }

    pub(super) fn pointer_moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = xy(event.position);
        let Some(mut press) = self.press.take() else {
            let held = cx.has_active_drag();
            if !held && self.dropping.take().is_some() {
                cx.notify();
            }
            let covered = self.viewer.is_some() || self.field.is_some() || self.how || held;
            let over = match self.scene.hit(x, y) {
                Hit::Card { board, id, .. } if !covered => Some((board, id)),
                _ => None,
            };
            return self.hover_on(over, cx);
        };
        if event.pressed_button != Some(MouseButton::Left) {
            // The button was let go where the window did not hear of it.
            self.press = Some(press);
            return self.pointer_up(true, window, cx);
        }
        if matches!(press.mode, Mode::Still) {
            if (x - press.at.0).hypot(y - press.at.1) < SLOP {
                self.press = Some(press);
                return;
            }
            press.mode = match press.hit {
                Hit::Card { board, id, .. } if self.scene.start_drag(board, id, x, y) => Mode::Drag,
                _ => {
                    let view = self.scene.grab();
                    Mode::Pan(view.x, view.y)
                }
            };
            self.hover_on(None, cx);
        }
        match press.mode {
            Mode::Drag => {
                // Each part of the path takes what is let go on it.
                let crumbs: Vec<(i64, Frame, String)> = self.crumbs.borrow().iter().map(|(id, b, name)| (*id, Frame { left: xy(b.origin).0, top: xy(b.origin).1, w: f64::from(f32::from(b.size.width)), h: f64::from(f32::from(b.size.height)) }, name.clone())).collect();
                self.scene.move_drag(x, y, &crumbs);
            }
            Mode::Pan(vx, vy) => {
                self.scene.pan_to(vx + x - press.at.0, vy + y - press.at.1);
                press.trail.push((Instant::now(), x, y));
                if press.trail.len() > 6 {
                    press.trail.remove(0);
                }
            }
            Mode::Still => {}
        }
        self.press = Some(press);
        cx.notify();
    }

    pub(super) fn pointer_up(&mut self, cancelled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(press) = self.press.take() else { return };
        match press.mode {
            Mode::Drag => {
                let dropped = self.scene.end_drag(cancelled);
                self.dropped(dropped, cx);
            }
            Mode::Pan(..) => {
                // Let go while moving, the view coasts on.
                if let (Some(first), Some(last)) = (press.trail.first(), press.trail.last()) {
                    let span = last.0.duration_since(first.0).as_secs_f64();
                    if span >= 0.008 && last.0.elapsed().as_secs_f64() <= 0.06 {
                        self.scene.fling((last.1 - first.1) / span, (last.2 - first.2) / span);
                    }
                }
            }
            Mode::Still if !cancelled => self.clicked(press.hit, window, cx),
            Mode::Still => {}
        }
        cx.notify();
    }

    /// A file opens out of its card. A folder opens on the board its card is on; a click on its name
    /// names it. A click beside everything on a board closes what is open on it.
    fn clicked(&mut self, hit: Hit, window: &mut Window, cx: &mut Context<Self>) {
        match hit {
            Hit::Card { board, id, name } => {
                if board == ROOT && self.scene.deleted() {
                    return;
                }
                let Some(folder) = self.scene.find(board, id).map(Item::is_folder) else { return };
                if !folder {
                    self.open_viewer(board, id, cx);
                } else if name && self.scene.live(board) {
                    self.start_naming(Naming::Card(board, id), window, cx);
                } else if self.scene.unfold(id, board, None) {
                    // Its card showed only the first things in it.
                    self.reload(cx);
                }
            }
            Hit::Board(board) => {
                self.scene.fold_on(board);
            }
            Hit::SheetName(id) => self.start_naming(Naming::Sheet(id), window, cx),
        }
    }
}
