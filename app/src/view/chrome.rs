//! What is on screen besides the canvas: where you are, while a folder is open, one line at the
//! bottom that says how to begin or what is happening, and how to connect an agent.

use gpui::{AnyElement, ClipboardItem, Context, Div, FontWeight, MouseButton, Window, canvas, div, prelude::*, px};
use librarian_canvas::scene::ROOT;

use super::{Library, button, draw::MONO};
use crate::theme::Theme;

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
        // It clears the window's own three buttons, which a full screen has none of.
        let left = if window.is_fullscreen() { 14. } else { 84. };
        let pill = div()
            .absolute()
            .left(px(left))
            .top(px(11.))
            .max_w(px(win.w as f32 - left - 14.))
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
