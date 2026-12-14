//! The field. Anything typed on the canvas, or ⌘K, opens it. It finds files by their names and by
//! what is in them, goes to folders, and runs the few commands there are, so that nothing else has
//! to be on screen.

use std::{
    collections::HashSet,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use gpui::{AnyElement, Context, Focusable, FontWeight, HighlightStyle, MouseButton, MouseMoveEvent, ObjectFit, Pixels, Point, ScrollHandle, StyledImage, StyledText, Window, div, img, point, prelude::*, px, relative};
use librarian::ops::bytes;
use librarian_canvas::{
    kinds::{Kind, kind_of},
    model::{Item, plural},
    scene::ROOT,
};

use super::{Fetched, Library, chrome::kbd, draw::Cover, fetch_covers, parse, place_of, search_path};
use crate::theme::Theme;

/// Every search that was ever asked for has its own number, so an answer that comes late is known.
static ASKED: AtomicU64 = AtomicU64::new(0);

pub struct Field {
    /// What is typed, as it was last searched for.
    text: String,
    /// What the relay found for it.
    found: Vec<Item>,
    recent: Vec<Item>,
    /// The row that Enter takes.
    sel: usize,
    asked: u64,
    /// The search for what is typed is on its way.
    pending: bool,
    /// Enter was pressed while it was: the first row is taken once it is here.
    waiting: bool,
    scroll: ScrollHandle,
    /// Where the pointer last was, to tell its moving from the rows moving under it.
    pointer: Point<Pixels>,
}

#[derive(Clone, Copy, PartialEq)]
enum Command {
    NewFolder,
    Tidy,
    Add,
    SeeAll,
    Deleted,
    Library,
    Connect,
    Update,
}

#[derive(Clone)]
enum Row {
    Thing(Item),
    /// A command: what it is called, where it would act, and whether it was named outright.
    Do(Command, &'static str, String, bool),
}

enum Line {
    Group(&'static str),
    Row(Row),
}

fn words_of(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// What was found in a file, with the words that were found set apart. The relay marks them `**so**`.
fn snippet(text: &str, th: &Theme) -> StyledText {
    let text = text.replace(['\n', '\r'], " ");
    let mut said = String::new();
    let mut marks = vec![];
    let mut rest = text.as_str();
    while let Some(at) = rest.find("**") {
        said.push_str(&rest[..at]);
        let after = rest[at..].trim_start_matches('*');
        let end = after.find('*').unwrap_or(after.len());
        let from = said.len();
        said.push_str(&after[..end]);
        marks.push((from..said.len(), HighlightStyle { font_weight: Some(FontWeight::MEDIUM), color: Some(th.text), ..Default::default() }));
        rest = after[end..].trim_start_matches('*');
    }
    said.push_str(rest);
    StyledText::new(said).with_highlights(marks)
}

impl Library {
    fn commands(&self) -> Vec<(Command, &'static str, &'static str, String)> {
        let top = self.scene.top();
        let here = self.scene.board(top).filter(|_| top != ROOT).map(|board| format!("in {}", board.data.folder.name)).unwrap_or_default();
        let deleted = self.scene.deleted();
        let mut out = vec![];
        if !deleted {
            out.push((Command::NewFolder, "New folder", "", here.clone()));
            out.push((Command::Tidy, "Tidy this board", "arrange columns clean", here.clone()));
            out.push((Command::Add, "Add files…", "upload", here));
        }
        out.push((Command::SeeAll, "See everything", "zoom out fit all", String::new()));
        out.push(match deleted {
            true => (Command::Library, "Back to the library", "deleted", String::new()),
            false => (Command::Deleted, "Show deleted", "trash bin restore", String::new()),
        });
        out.push((Command::Connect, "Connect an agent…", "mcp claude", String::new()));
        out.push((Command::Update, "Check for updates", "new version release upgrade", String::new()));
        out
    }

    /// The rows as they are drawn, under the names of their groups.
    fn lines(&self) -> Vec<Line> {
        let Some(field) = &self.field else { return vec![] };
        let text = field.text.trim();
        let commands = self.commands();
        let row = |sure: bool| move |c: &(Command, &'static str, &'static str, String)| Row::Do(c.0, c.1, c.3.clone(), sure);
        let mut groups: Vec<(&'static str, Vec<Row>)> = vec![];
        if text.is_empty() {
            groups.push(("Recent", field.recent.iter().cloned().map(Row::Thing).collect()));
            groups.push(("Commands", commands.iter().map(row(false)).collect()));
        } else {
            let words = words_of(text);
            let lower = text.to_lowercase();
            let fits = |c: &&(Command, &'static str, &'static str, String)| {
                let said = words_of(&format!("{} {}", c.1, c.2));
                words.iter().all(|word| said.iter().any(|has| has.starts_with(word.as_str())))
            };
            // A command that is named outright comes before what was found. One that only matches comes after.
            let (named, other): (Vec<_>, Vec<_>) = commands.iter().filter(fits).partition(|c| c.1.to_lowercase().starts_with(&lower));
            groups.push(("Commands", named.into_iter().map(row(true)).collect()));
            groups.push(("Files and folders", field.found.iter().cloned().map(Row::Thing).collect()));
            groups.push(("Commands", other.into_iter().map(row(false)).collect()));
        }
        groups.retain(|group| !group.1.is_empty());
        if let Some(first) = groups.first_mut().filter(|_| !text.is_empty()) {
            first.0 = "";
        }
        let mut out = vec![];
        for (name, rows) in groups {
            if !name.is_empty() {
                out.push(Line::Group(name));
            }
            out.extend(rows.into_iter().map(Line::Row));
        }
        out
    }

    fn rows(&self) -> Vec<Row> {
        self.lines().into_iter().filter_map(|line| if let Line::Row(row) = line { Some(row) } else { None }).collect()
    }

    /// Asks the relay for what is typed, a moment after the typing stops.
    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = &mut self.field else { return };
        let mine = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
        field.asked = mine;
        field.waiting = false;
        let text = field.text.trim().to_string();
        if text.is_empty() {
            field.pending = false;
            field.found.clear();
            return;
        }
        field.pending = true;
        let client = self.client.clone();
        let have: HashSet<i64> = self.covers.keys().copied().collect();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(90)).await;
            if !this.update(cx, |this, _| this.field.as_ref().is_some_and(|field| field.asked == mine)).unwrap_or(false) {
                return;
            }
            let words = text.clone();
            let reply = cx
                .background_spawn(async move {
                    let items: Vec<Item> = client.get(&search_path(&words)).and_then(parse).unwrap_or_default();
                    let covers = fetch_covers(&client, &items, &have);
                    (items, covers)
                })
                .await;
            this.update_in(cx, |this, window, cx| this.found(mine, &text, reply, window, cx)).ok();
        })
        .detach();
    }

    fn found(&mut self, mine: u64, text: &str, (mut items, covers): (Vec<Item>, Vec<Fetched>), window: &mut Window, cx: &mut Context<Self>) {
        self.keep_covers(covers);
        let Some(field) = self.field.as_mut().filter(|field| field.asked == mine) else { return };
        // The relay ranks by what is in a file. Here a name that was typed comes first.
        let lower = text.to_lowercase();
        let words = words_of(text);
        items.sort_by_key(|it| {
            let name = it.name.to_lowercase();
            if name.starts_with(&lower) {
                0
            } else if words.iter().all(|word| name.contains(word.as_str())) {
                1
            } else {
                2
            }
        });
        field.found = items;
        field.pending = false;
        if std::mem::take(&mut field.waiting) {
            self.choose(None, window, cx);
        }
        cx.notify();
    }

    /// The text in the field changed.
    pub(super) fn typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.ask.read(cx).text().to_string();
        let Some(field) = &mut self.field else { return };
        if field.text == text {
            return;
        }
        field.text = text;
        field.sel = 0;
        field.scroll.set_offset(point(px(0.), px(0.)));
        self.search(window, cx);
        cx.notify();
    }

    pub(super) fn open_field(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.is_some() || self.scene.dragging() || !self.scene.ready() {
            return;
        }
        self.close_viewer(cx);
        self.finish_naming(true, window, cx);
        self.field = Some(Field {
            text: text.to_string(),
            found: vec![],
            recent: vec![],
            sel: 0,
            asked: 0,
            pending: false,
            waiting: false,
            scroll: ScrollHandle::new(),
            pointer: window.mouse_position(),
        });
        self.ask.update(cx, |ask, cx| ask.set_text_to_go_on(text, cx));
        window.focus(&self.ask.focus_handle(cx));
        self.search(window, cx);
        // The few files that were added or changed last are offered before anything is typed.
        let have: HashSet<i64> = self.covers.keys().copied().collect();
        self.call(
            cx,
            move |client| {
                let items: Vec<Item> = client.get("/api/recent").and_then(parse)?;
                let covers = fetch_covers(client, &items, &have);
                Ok((items, covers))
            },
            |this, reply, _| {
                let Ok((items, covers)) = reply else { return };
                this.keep_covers(covers);
                if let Some(field) = &mut this.field {
                    field.recent = items;
                }
            },
        );
        cx.notify();
    }

    pub(super) fn close_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.take().is_none() {
            return;
        }
        window.focus(&self.focus);
        cx.notify();
    }

    /// Moves to the row `by` after the one that Enter takes, and keeps it in sight.
    pub(super) fn point(&mut self, by: i32, cx: &mut Context<Self>) {
        let lines = self.lines();
        let rows = lines.iter().filter(|line| matches!(line, Line::Row(_))).count();
        let Some(field) = self.field.as_mut().filter(|_| rows > 0) else { return };
        field.sel = (field.sel as i32 + by).clamp(0, rows as i32 - 1) as usize;
        // The names of the groups are among what scrolls.
        let child = lines.iter().enumerate().filter(|(_, line)| matches!(line, Line::Row(_))).nth(field.sel).map(|(child, _)| child);
        if let Some(child) = child {
            // The first row comes with the name of its group.
            field.scroll.scroll_to_item(if field.sel == 0 { 0 } else { child });
        }
        cx.notify();
    }

    /// Takes a row: the one that was clicked, or the one that Enter is on. While the relay's answer
    /// to what was typed is on its way the first row may still change, unless it is a command that
    /// was named, so Enter waits for it. A row that was clicked is taken as it is.
    pub(super) fn choose(&mut self, clicked: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(field) = &mut self.field else { return };
        let row = rows.into_iter().nth(clicked.unwrap_or(field.sel));
        if clicked.is_none() && field.pending && !matches!(row, Some(Row::Do(.., true))) {
            field.waiting = true;
            return;
        }
        let Some(row) = row else { return };
        self.close_field(window, cx);
        match row {
            Row::Thing(it) => self.show(it, cx),
            Row::Do(command, ..) => self.run(command, cx),
        }
    }

    /// Goes to where a thing is. A file is then opened there, out of its card.
    fn show(&mut self, it: Item, cx: &mut Context<Self>) {
        if it.is_folder() {
            return self.go(it.id, None, cx);
        }
        // What is in the Inbox is on the library's board.
        let inbox = self.scene.board(ROOT).and_then(|board| board.data.inbox.as_ref().map(|inbox| inbox.id));
        let home = it.parent.filter(|parent| Some(*parent) != inbox).unwrap_or(ROOT);
        self.go(home, Some(it.id), cx);
    }

    fn run(&mut self, command: Command, cx: &mut Context<Self>) {
        match command {
            Command::NewFolder => self.new_folder(cx),
            Command::Tidy => self.tidy(cx),
            Command::Add => self.choose_files(cx),
            Command::SeeAll => self.scene.see_all(),
            Command::Deleted | Command::Library => self.show_deleted(cx),
            Command::Connect => self.how = true,
            Command::Update => self.updates.update(cx, |updates, cx| updates.check(true, cx)),
        }
        cx.notify();
    }

    fn row(&self, row: &Row, n: usize, th: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let field = self.field.as_ref();
        let text = field.map(|field| field.text.trim()).unwrap_or_default();
        let base = div()
            .id(("row", n))
            .w_full()
            .min_h(px(36.))
            .px(px(12.))
            .py(px(5.))
            .flex()
            .items_center()
            .gap(px(11.))
            .rounded(px(8.))
            .text_color(th.ink)
            .cursor_pointer()
            .when(field.is_some_and(|field| field.sel == n), |row| row.bg(th.tint))
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                let Some(field) = this.field.as_mut().filter(|field| field.pointer != event.position) else { return };
                field.pointer = event.position;
                if field.sel != n {
                    field.sel = n;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.choose(Some(n), window, cx)));
        let side = |said: String| div().flex_none().max_w(relative(0.42)).truncate().text_size(px(12.5)).text_color(th.dim).child(said);
        match row {
            Row::Do(_, say, more, _) => base.child(div().flex_1().min_w_0().truncate().child(*say)).when(!more.is_empty(), |row| row.child(side(more.clone()))).into_any_element(),
            Row::Thing(it) => {
                let kind = kind_of(it);
                let icon = div().flex_none().size(px(26.)).overflow_hidden();
                let icon = match it.head.and_then(|head| self.covers.get(&head)) {
                    _ if kind == Kind::Folder => icon.rounded(px(8.)).bg(th.tint2),
                    Some(Cover::Ready(image)) if kind.drawn() => icon.rounded(px(5.)).bg(th.page).shadow(th.hair()).child(img(image.clone()).size_full().object_fit(ObjectFit::Cover).rounded(px(5.))),
                    // Anything else is a page with a few lines on it.
                    _ => icon.rounded(px(5.)).bg(th.page).shadow(th.hair()).flex().flex_col().justify_center().gap(px(3.)).pl(px(6.)).children([14., 11., 13.].map(|w| div().w(px(w)).h(px(2.)).bg(th.bar))),
                };
                let dot = self.unseen(it).then(|| div().flex_none().size(px(7.)).rounded_full().bg(th.accent));
                // What was found in a file is shown when its name alone does not say why it is here.
                let name = it.name.to_lowercase();
                let named = words_of(text).iter().all(|word| name.contains(word.as_str()));
                let found = it.snippet.as_deref().filter(|_| !named).map(|found| div().truncate().text_size(px(12.5)).line_height(px(17.)).text_color(th.dim).child(snippet(found, th)));
                base.child(icon)
                    .child(div().flex_1().min_w_0().flex().flex_col().child(div().flex().items_center().gap(px(6.)).children(dot).child(div().min_w_0().truncate().child(it.name.clone()))).children(found))
                    .child(side(place_of(it)))
                    .into_any_element()
            }
        }
    }

    pub(super) fn field_layer(&self, th: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let field = self.field.as_ref()?;
        let win = self.scene.win;
        let text = field.text.trim();
        let mut n = 0;
        let rows: Vec<AnyElement> = self
            .lines()
            .iter()
            .map(|line| match line {
                Line::Group(name) => div().px(px(12.)).pt(px(8.)).pb(px(4.)).text_size(px(12.)).line_height(px(16.)).text_color(th.dim).child(*name).into_any_element(),
                Line::Row(row) => {
                    n += 1;
                    self.row(row, n - 1, th, cx)
                }
            })
            .collect();
        let none = rows.is_empty().then(|| {
            let said = if field.pending { "Looking…".to_string() } else { format!("Nothing matches every word of “{text}”. Try fewer words.") };
            div().px(px(12.)).pt(px(16.)).pb(px(18.)).text_color(th.dim).child(said)
        });
        let key = |keys: &[&str], does: &'static str| div().flex().items_center().gap(px(5.)).children(keys.iter().map(|key| kbd(key, th))).child(does);
        let all = self.scene.board(ROOT).map(|root| format!("{} · {}", plural(root.data.files, "file"), bytes(root.data.bytes))).unwrap_or_default();
        let foot = div()
            .px(px(18.))
            .py(px(9.))
            .flex()
            .justify_between()
            .gap(px(16.))
            .border_t_1()
            .border_color(th.line)
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(th.dim)
            .whitespace_nowrap()
            .child(all)
            .child(div().flex().gap(px(14.)).child(key(&["↑", "↓"], "move")).child(key(&["↵"], "choose")).child(key(&["esc"], "close")));
        let asked = div()
            .w(px((win.w as f32 - 24.).min(560.)))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(14.))
            .bg(th.float)
            .shadow(th.deep())
            .text_size(px(14.))
            .line_height(px(20.))
            .occlude()
            .child(div().h(px(52.)).px(px(18.)).flex().items_center().text_size(px(16.)).line_height(px(22.)).text_color(th.ink).child(self.ask.clone()))
            .child(
                div()
                    .id("rows")
                    .max_h(px((win.h as f32 * 0.62).min(548.)))
                    .p(px(6.))
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&field.scroll)
                    .border_t_1()
                    .border_color(th.line)
                    .children(rows)
                    .children(none),
            )
            .child(foot);
        let behind = div()
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .bg(th.dimmed)
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_field(window, cx)))
            .child(div().absolute().left_0().right_0().top(px((win.h as f32 * 0.18).min(150.))).flex().justify_center().child(asked));
        Some(behind.into_any_element())
    }
}
