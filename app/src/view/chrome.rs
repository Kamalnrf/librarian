//! What is on screen besides the canvas: where you are, while a folder is open, the mark in the
//! corner when there is a newer version, one line at the bottom that says how to begin or what is
//! happening, and how to connect an agent.

use gpui::{AnyElement, App, ClipboardItem, Context, Div, FontWeight, MouseButton, Window, canvas, div, prelude::*, px, rgb};
use librarian_canvas::{scene::ROOT, spring::Step};

use super::{Library, button, draw::MONO};
use crate::{
    theme::Theme,
    update::{self, Phase, Updates},
};

/// The mark and the parts that are its size: it is a circle this wide when it says nothing, and
/// the buttons beside what it says sit as far in from its edge as they are from its top.
const MARK: f32 = 32.;
const INSET: f32 = 4.;

/// The app's own mark, the paper screen with its open panel, drawn 22 points high. Its twelve
/// panes light up as a download goes, and the librarian looks out of the panel while something
/// waits for you.
fn shoji(lit: usize, looking: bool) -> Div {
    // Drawn on a grid of 20, the same as the icon's.
    const K: f32 = 22. / 20.;
    let part = |x: f32, y: f32, w: f32, h: f32, r: f32, color: u32| div().absolute().left(px(x * K)).top(px(y * K)).w(px(w * K)).h(px(h * K)).rounded(px(r * K)).bg(rgb(color));
    let mut mark = div().relative().flex_none().size(px(22.)).child(part(2.6, 1.6, 14.8, 16.8, 3.4, 0xd6b67c));
    let mut n = 0;
    for y in [3., 6.62, 10.24, 13.86] {
        for x in [4., 7.12, 13.36] {
            mark = mark.child(part(x, y, 2.65, 3.15, 0.5, if n < lit { 0xfffaf2 } else { 0xc9ad78 }));
            n += 1;
        }
    }
    mark = mark.child(part(10.24, 3., 2.65, 14., 0.6, 0x2d63ee));
    if looking {
        for x in [10.45, 11.5] {
            mark = mark.child(part(x, 7.6, 1.2, 1.2, 0.6, 0xdbe8ff));
        }
    }
    mark
}

/// What to do when the mark's button is clicked.
type Act = fn(&mut Updates, &mut Context<Updates>);

/// What the mark says: its words, how far a download is, its button and whether it can be
/// closed, and how its own picture looks.
struct Says {
    words: String,
    at: Option<u8>,
    button: Option<(&'static str, Act)>,
    /// The button is for something to look at rather than something to do.
    soft: bool,
    close: bool,
    lit: usize,
    looking: bool,
}

fn says(phase: &Phase) -> Says {
    let plain = |words: String| Says { words, at: None, button: None, soft: false, close: false, lit: 12, looking: false };
    let version = update::VERSION;
    match phase {
        Phase::Quiet | Phase::Checking => plain("Checking for updates…".into()),
        Phase::Current => Says { close: true, ..plain(format!("Librarian {version} is up to date")) },
        Phase::Unchecked => Says { button: Some(("Try again", |u, cx| u.check(true, cx))), close: true, looking: true, ..plain("Couldn't check for updates".into()) },
        Phase::Out(new) => Says { button: Some((update::update_label(), Updates::update)), close: true, looking: true, ..plain(format!("Librarian {new} is out")) },
        Phase::Downloading(new, at) => Says { at: Some(*at), lit: (usize::from(*at) * 12 + 50) / 100, ..plain(format!("Downloading {new}")) },
        Phase::Ready(new) => Says { button: Some(("Restart", Updates::restart)), looking: true, ..plain(format!("{new} is ready")) },
        Phase::Failed(new, said) => Says { button: Some(("Try again", Updates::update)), close: true, looking: true, ..plain(format!("{said} {new}")) },
        Phase::Handed(_) => Says { close: true, looking: true, ..plain(update::handed_words().into()) },
        Phase::Updated => Says { button: Some(("What's new", Updates::notes)), soft: true, close: true, ..plain(format!("Updated to {version}")) },
    }
}

/// The same thing said, though a download may have gone further.
fn alike(a: &Phase, b: &Phase) -> bool {
    match (a, b) {
        (Phase::Downloading(a, _), Phase::Downloading(b, _)) => a == b,
        _ => a == b,
    }
}

/// A key, as it is written on one.
pub(super) fn kbd(key: &str, th: &Theme) -> Div {
    let fill = if th.dark { gpui::white().opacity(0.1) } else { gpui::black().opacity(0.06) };
    div().flex_none().px(px(5.)).rounded(px(4.)).bg(fill).text_size(px(11.)).line_height(px(16.)).text_color(th.text).child(key.to_string())
}

/// The command line that comes inside the app, as it is typed in a shell.
fn command() -> String {
    // An AppImage runs from a folder that is gone once it quits, so its copy cannot be named.
    if std::env::var_os("APPIMAGE").is_some() {
        return "librarian".into();
    }
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(format!("librarian{}", std::env::consts::EXE_SUFFIX)))).filter(|path| path.is_file());
    match beside.map(|path| path.display().to_string()) {
        Some(path) if path.contains(' ') => format!("\"{path}\""),
        Some(path) => path,
        None => "librarian".into(),
    }
}

impl Library {
    /// Where you are. It is there only while a folder is open, and each part of it takes what is
    /// dropped on it.
    pub(super) fn path(&self, th: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let deleted = self.scene.deleted();
        let crumbs: Vec<(i64, String)> = match deleted {
            true => vec![(ROOT, String::new()), (0, "Deleted".into())],
            false => self.scene.board(self.scene.top())?.data.crumbs.clone(),
        };
        if crumbs.len() < 2 {
            return None;
        }
        let win = self.scene.win;
        let last = crumbs.len() - 1;
        let target = self.scene.drag_crumb();
        let mut parts: Vec<AnyElement> = crumbs
            .iter()
            .enumerate()
            .map(|(n, (id, name))| {
                let id = *id;
                let said = if name.is_empty() { "Library".to_string() } else { name.clone() };
                if n == last {
                    return div().flex_none().max_w(px(win.w as f32 * 0.5)).px(px(8.)).py(px(3.)).truncate().text_color(th.ink).font_weight(FontWeight::MEDIUM).child(said).into_any_element();
                }
                // Where it is drawn is kept, so a card that is carried over it can be let go on it.
                let takes = (!deleted).then(|| {
                    let crumbs = self.crumbs.clone();
                    let name = if name.is_empty() { "the library".to_string() } else { name.clone() };
                    canvas(move |bounds, _, _| crumbs.borrow_mut().push((id, bounds, name)), |_, _, _, _| {}).absolute().left_0().top_0().size_full()
                });
                button(("crumb", n))
                    .relative()
                    .min_w_0()
                    .px(px(8.))
                    .py(px(3.))
                    .rounded_full()
                    .truncate()
                    .hover(|part| part.bg(th.tint).text_color(th.ink))
                    .when(target == Some(id), |part| part.bg(th.accent.opacity(0.16)).text_color(th.accent))
                    .on_click(cx.listener(move |this, _, _, cx| this.go(id, None, cx)))
                    .child(said)
                    .children(takes)
                    .into_any_element()
            })
            .collect();
        // A long way down shows its two ends.
        if parts.len() > 4 {
            let ends = parts.split_off(parts.len() - 2);
            parts.truncate(1);
            parts.push(div().flex_none().px(px(8.)).child("…").into_any_element());
            parts.extend(ends);
        }
        let between = parts.len() - 1;
        let mut row = vec![];
        for (n, part) in parts.into_iter().enumerate() {
            row.push(part);
            if n < between {
                row.push(div().flex_none().opacity(0.55).child("›").into_any_element());
            }
        }
        // It clears the window's own three buttons, which a full screen has none of, and the mark.
        let left = if window.is_fullscreen() { 14. } else { 84. };
        let mark = if self.mark_said.is_some() { self.mark_w.x(0) as f32 + 8. } else { 0. };
        let pill = div()
            .absolute()
            .left(px(left))
            .top(px(11.))
            .max_w(px(win.w as f32 - left - 14. - mark))
            .h(px(32.))
            .px(px(5.))
            .flex()
            .items_center()
            .gap(px(1.))
            .rounded_full()
            .bg(th.float)
            .shadow(th.pop())
            .text_color(th.dim)
            .whitespace_nowrap()
            .occlude()
            .children(row);
        Some(pill.into_any_element())
    }

    /// Moves the mark on. It opens to fit what it says, closes to a circle, and fades away once
    /// there is nothing to say.
    pub(super) fn tick_mark(&mut self, dt: f64, cx: &App) -> bool {
        let (phase, open) = {
            let updates = self.updates.read(cx);
            (updates.phase.clone(), updates.open)
        };
        let quiet = phase == Phase::Quiet;
        if !quiet {
            // Something else is said: it rises into place.
            if self.mark_said.as_ref().is_some_and(|said| !alike(said, &phase)) {
                self.mark_in.jump(&[(0, 0.)]);
                self.mark_in.aim(&[(0, 1.)]);
            }
            self.mark_said = Some(phase);
            let fits = f64::from(self.mark_fits.get());
            // What it says is laid out before it shows, so it opens to the right width.
            let width = if open { fits } else { f64::from(MARK) };
            if width > 0. {
                if self.mark_on.to(0) < 1. && self.mark_on.x(0) < 0.02 {
                    self.mark_w.jump(&[(0, width)]);
                } else if (self.mark_w.to(0) - width).abs() > 0.25 {
                    self.mark_w.aim(&[(0, width)]);
                }
                if self.mark_on.to(0) < 1. {
                    self.mark_on.aim(&[(0, 1.)]);
                }
            }
        } else if self.mark_said.is_some() && self.mark_on.to(0) > 0. {
            self.mark_on.aim(&[(0, 0.)]);
        }
        let motion = self.scene.motion;
        let mut moving = false;
        for body in [&mut self.mark_w, &mut self.mark_on, &mut self.mark_in] {
            moving |= body.step(dt, motion) == Step::Moving;
        }
        // Only once it has faded away: before it is first measured it is also at rest at nothing.
        if quiet && self.mark_said.is_some() && self.mark_on.to(0) == 0. && !self.mark_on.live() {
            self.mark_said = None;
            self.mark_fits.set(0.);
        }
        moving
    }

    /// The mark in the corner, while there is a newer version or Librarian was asked about one.
    /// Clicking the mark itself shows or hides what it says.
    pub(super) fn mark(&self, th: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let says = says(self.mark_said.as_ref()?);
        let on = self.mark_on.x(0).clamp(0., 1.) as f32;
        let come = self.mark_in.x(0).clamp(0., 1.) as f32;
        let fits = self.mark_fits.clone();
        let measure = canvas(
            move |bounds, window, _| {
                let width = f32::from(bounds.size.width);
                if (fits.get() - width).abs() > 0.25 {
                    fits.set(width);
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .left_0()
        .top_0()
        .size_full();
        let glyph = button("update-mark")
            .flex_none()
            .size(px(MARK))
            .flex()
            .items_center()
            .justify_center()
            .child(shoji(says.lit, says.looking))
            .on_click(cx.listener(|this, _, _, cx| this.updates.update(cx, |updates, cx| updates.toggle(cx))));
        let act = says.button.map(|(label, act)| {
            let (fill, ink, over) = if says.soft { (th.tint, th.ink, th.tint2) } else { (th.ink, th.paper, th.text) };
            button("update-act")
                .flex_none()
                .ml(px(10.))
                .h(px(MARK - 2. * INSET))
                .px(px(10.))
                // Set small, the font sits half a point low; this centres its capitals.
                .pb(px(1.))
                .flex()
                .items_center()
                .rounded_full()
                .bg(fill)
                .text_color(ink)
                .text_size(px(12.5))
                .line_height(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .hover(move |it| it.bg(over))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.updates.update(cx, |updates, cx| act(updates, cx))))
        });
        let close = says.close.then(|| {
            button("update-close")
                .flex_none()
                .ml(px(if act.is_some() { INSET } else { 10. }))
                .size(px(MARK - 2. * INSET))
                .pb(px(1.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(th.tint)
                .text_color(th.dim)
                .text_size(px(11.))
                .hover(|it| it.bg(th.tint2).text_color(th.ink))
                .child("✕")
                .on_click(cx.listener(|this, _, _, cx| this.updates.update(cx, |updates, cx| updates.close(cx))))
        });
        // Words that end the mark get the room a button would have around it.
        let end = if act.is_none() && close.is_none() { 12. } else { INSET };
        let said = div()
            .relative()
            .top(px((1. - come) * 3.))
            .opacity(come)
            .flex()
            .items_center()
            .pl(px(INSET))
            .child(div().text_color(th.ink).child(says.words))
            .children(says.at.map(|at| div().ml(px(6.)).min_w(px(30.)).text_color(th.dim).child(format!("{at}%"))))
            .children(act)
            .children(close);
        let row = div().relative().flex().flex_none().items_center().h(px(MARK)).pr(px(end)).whitespace_nowrap().child(glyph).child(said).child(measure);
        let mark = div()
            .id("update")
            .absolute()
            .right(px(14.))
            .top(px(11. - 6. * (1. - on)))
            .w(px(self.mark_w.x(0) as f32))
            .h(px(MARK))
            .rounded_full()
            .overflow_hidden()
            .bg(th.float)
            .shadow(th.pop())
            .opacity(on)
            .occlude()
            // Laid out at its own width, however wide the mark is, so it is cut off rather than
            // squeezed while the mark opens.
            .child(div().absolute().left_0().top_0().h_full().w(px(2000.)).flex().child(row));
        Some(mark.into_any_element())
    }

    /// The one line at the bottom: how to begin, or what is happening.
    pub(super) fn line(&self, th: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.viewer.is_some() || !self.scene.ready() {
            return None;
        }
        let note = if !self.note.is_empty() {
            Some(self.note.clone())
        } else if self.adding > 0 {
            Some("Adding…".to_string())
        } else {
            None
        };
        let said = match note {
            Some(note) => div().h(px(30.)).px(px(12.)).flex().items_center().rounded_full().bg(th.float).shadow(th.pop()).text_color(th.ink).whitespace_nowrap().child(note).into_any_element(),
            // It is there only at rest.
            None if self.field.is_some() || self.dropping.is_some() || self.scene.top() != ROOT || self.scene.deleted() || self.scene.dragging() => return None,
            None => button("hint")
                .h(px(30.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded_full()
                .bg(th.paper.opacity(0.82))
                .text_color(th.dim)
                .hover(|hint| hint.text_color(th.ink))
                .whitespace_nowrap()
                .child("Type to find or do anything")
                .child(kbd(if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl K" }, th))
                .on_click(cx.listener(|this, _, window, cx| this.open_field("", window, cx)))
                .into_any_element(),
        };
        Some(div().absolute().left_0().right_0().bottom(px(14.)).flex().justify_center().child(said).into_any_element())
    }

    /// What was just done, and a way to take it back.
    pub(super) fn toast_line(&self, th: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.toast.as_ref()?;
        let undo = toast.undo.is_some().then(|| button("undo").flex_none().font_weight(FontWeight::SEMIBOLD).child("Undo").on_click(cx.listener(|this, _, _, cx| this.undo(cx))));
        let said = div()
            .max_w(px((self.scene.win.w as f32 * 0.92).min(560.)))
            .px(px(16.))
            .py(px(9.))
            .flex()
            .items_center()
            .gap(px(16.))
            .rounded(px(12.))
            .bg(th.ink)
            .text_color(th.paper)
            .shadow(th.pop())
            .occlude()
            .child(div().min_w_0().child(toast.text.clone()))
            .children(undo);
        Some(div().absolute().left_0().right_0().bottom(px(54.)).flex().justify_center().child(said).into_any_element())
    }

    /// How an agent is given the library.
    pub(super) fn how_layer(&self, th: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.how {
            return None;
        }
        let librarian = command();
        let register = format!("claude mcp add librarian -- {librarian} mcp");
        let pre = |text: String| div().px(px(12.)).py(px(10.)).rounded(px(8.)).bg(th.tint).font_family(MONO).text_size(px(12.5)).line_height(px(20.)).child(text);
        let copy = register.clone();
        let registered = div().relative().child(pre(register)).child(
            button("copy-register")
                .absolute()
                .right(px(8.))
                .top(px(8.))
                .px(px(8.))
                .py(px(2.))
                .rounded(px(6.))
                .bg(th.float)
                .shadow(th.pop())
                .text_size(px(12.))
                .text_color(th.text)
                .child("Copy")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                    this.say("Copied. Paste it into a terminal.", None, cx);
                })),
        );
        let examples = ["search \"tax return\"", "read /Inbox/plan.md", "write \"# Notes\" --path /Projects/notes.md", "put photo.jpg report.pdf --to /Inbox"].map(|rest| format!("librarian {rest}")).join("\n");
        let sheet = div()
            .w(px((self.scene.win.w as f32 * 0.92).min(600.)))
            .px(px(24.))
            .py(px(22.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(16.))
            .bg(th.float)
            .shadow(th.deep())
            .text_size(px(14.))
            .line_height(px(21.))
            .text_color(th.ink)
            .occlude()
            .child(div().text_size(px(18.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).child("Connect an agent"))
            .child("An agent on this Mac uses the library as you, with no token. Register it once:")
            .child(registered)
            .child("Any agent with a shell can run the same eight operations with the librarian command that comes in the app:")
            .child(pre(examples))
            .child(format!("The relay also serves MCP over HTTP at {}/mcp. What an agent adds is recorded under its own name.", self.client.base))
            .child(
                div().flex().child(
                    button("close-how")
                        .px(px(14.))
                        .py(px(5.))
                        .rounded_full()
                        .bg(th.ink)
                        .text_color(th.paper)
                        .font_weight(FontWeight::MEDIUM)
                        .child("Close")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.how = false;
                            cx.notify();
                        })),
                ),
            );
        let behind = div()
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(th.dimmed)
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.how = false;
                    cx.notify();
                }),
            )
            .child(sheet);
        Some(behind.into_any_element())
    }
}
