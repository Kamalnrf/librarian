//! Files drawn as what they are: a picture, a page of Markdown, source with its words coloured, a
//! table. The same drawing is used small on a card and at full size when the file is open.

use std::{cell::Cell, collections::HashMap, ops::Range, sync::Arc};

use gpui::{
    AnyElement, Div, FontStyle, FontWeight, HighlightStyle, Image, InteractiveText, ObjectFit, SharedString, StrikethroughStyle, StyledImage, StyledText, UnderlineStyle,
    div, img, linear_color_stop, linear_gradient, prelude::*, px,
};
use librarian::ops::bytes;
use librarian_canvas::{
    kinds::{Kind, ext},
    model::Item,
    text::{self, Block, Line, Tone},
    view::Frame,
};

use crate::theme::Theme;

#[cfg(target_os = "macos")]
pub const MONO: &str = "Menlo";
#[cfg(not(target_os = "macos"))]
pub const MONO: &str = "DejaVu Sans Mono";
/// How wide a Menlo or DejaVu Sans Mono character is for its size.
const MONO_ADVANCE: f32 = 0.602;

/// The picture the relay drew for a version of a file, or that it could not draw one.
pub enum Cover {
    Ready(Arc<Image>),
    Failed,
}

/// Covers by the version they are of: the cover of a version never changes.
pub type Covers = HashMap<i64, Cover>;

pub struct CodeLine {
    pub text: SharedString,
    pub tones: Vec<(Range<usize>, Tone)>,
}

/// A text file, read once into what is drawn. It is read off the main thread, so it can be sent.
pub enum Doc {
    Code(Arc<Vec<CodeLine>>),
    Md(Vec<Block>),
    Table {
        rows: Arc<Vec<Vec<SharedString>>>,
        /// For each column: whether it holds only numbers.
        numeric: Vec<bool>,
        /// For each column: how many characters its widest cell has, up to what a cell shows.
        chars: Vec<usize>,
        /// The file has more rows than were read.
        more: bool,
    },
    Text(Arc<Vec<CodeLine>>),
}

/// What is drawn of text files, by version.
pub type Docs = HashMap<i64, Arc<Doc>>;

/// The most characters a cell of a table shows.
const CELL: usize = 38;

impl Doc {
    pub fn read(kind: Kind, name: &str, source: &str) -> Doc {
        match kind {
            Kind::Md => Doc::Md(text::markdown(source)),
            Kind::Table => {
                let (rows, more) = text::table(source, 3000);
                let numeric = text::columns(&rows, 60);
                let chars = (0..numeric.len()).map(|c| rows.iter().take(200).filter_map(|row| row.get(c)).map(|cell| cell.chars().count()).max().unwrap_or(0).clamp(2, CELL)).collect();
                let rows = rows.into_iter().map(|row| row.into_iter().map(SharedString::from).collect()).collect();
                Doc::Table { rows: Arc::new(rows), numeric, chars, more }
            }
            Kind::Code => Doc::Code(Arc::new(code_lines(source, text::mode(&ext(name))))),
            _ => Doc::Text(Arc::new(code_lines(source, None))),
        }
    }
}

/// Source as lines, each with the parts of it to colour.
pub fn code_lines(source: &str, mode: Option<text::Mode>) -> Vec<CodeLine> {
    // A tab is drawn as four spaces; the window's text has no tab stops.
    let source = source.replace("\r\n", "\n").replace('\t', "    ");
    let tones = mode.map(|mode| text::highlight(&source, mode)).unwrap_or_default();
    let mut out = vec![];
    let mut start = 0;
    let mut first = 0;
    for line in source.split('\n') {
        let end = start + line.len();
        while first < tones.len() && tones[first].0.end <= start {
            first += 1;
        }
        // A comment or a string can go over several lines; each line takes its part.
        let mine = tones[first..]
            .iter()
            .take_while(|(at, _)| at.start < end)
            .filter_map(|(at, tone)| {
                let (a, b) = (at.start.max(start), at.end.min(end));
                (a < b).then(|| (a - start..b - start, *tone))
            })
            .collect();
        out.push(CodeLine { text: line.to_string().into(), tones: mine });
        start = end + 1;
    }
    out
}

fn tone_style(tone: Tone, th: &Theme) -> HighlightStyle {
    match tone {
        Tone::Comment => HighlightStyle { color: Some(th.dim), font_style: Some(FontStyle::Italic), ..Default::default() },
        Tone::String => HighlightStyle { color: Some(th.hl_s), ..Default::default() },
        Tone::Key => HighlightStyle { color: Some(th.hl_k), ..Default::default() },
        Tone::Number => HighlightStyle { color: Some(th.hl_n), ..Default::default() },
        Tone::Word => HighlightStyle { color: Some(th.accent), ..Default::default() },
    }
}

pub fn code_line(line: &CodeLine, th: &Theme) -> StyledText {
    StyledText::new(line.text.clone()).with_highlights(line.tones.iter().map(|(at, tone)| (at.clone(), tone_style(*tone, th))))
}

/// Lines of source, one under the other, none of them wrapped.
pub fn code(lines: &[CodeLine], size: f32, th: &Theme) -> Div {
    let height = px(size * 1.6);
    div().flex().flex_col().font_family(MONO).text_size(px(size)).line_height(height).whitespace_nowrap().children(lines.iter().map(|line| div().h(height).child(code_line(line, th))))
}

/// How wide each column of a table is drawn at a size of text.
pub fn column_widths(chars: &[usize], size: f32) -> Vec<f32> {
    chars.iter().map(|n| *n as f32 * size * MONO_ADVANCE + 16. * size / 12.).collect()
}

/// One row of a table. `number` is what goes in the margin before it: nothing for the head.
pub fn table_row(row: &[SharedString], widths: &[f32], numeric: &[bool], head: bool, number: Option<Option<usize>>, size: f32, th: &Theme) -> Div {
    let pad = 5. * size / 12.;
    let cell = |c: usize, width: f32| {
        let said = row.get(c).cloned().unwrap_or_default();
        let right = numeric.get(c).copied().unwrap_or(false);
        div().flex_none().w(px(width)).pr(px(16. * size / 12.)).truncate().when(right, |cell| cell.text_right()).child(said)
    };
    div()
        .flex()
        .flex_none()
        .py(px(pad))
        .border_b_1()
        .border_color(if head { th.faint } else { th.line })
        .when(head, |row| row.font_weight(FontWeight::SEMIBOLD))
        .children(number.map(|n| div().flex_none().w(px(size * MONO_ADVANCE * 5.)).pr(px(14.)).text_right().text_color(th.faint).child(n.map(|n| n.to_string()).unwrap_or_default())))
        .children(widths.iter().enumerate().map(|(c, width)| cell(c, *width)))
}

/// A line of Markdown as text with its bold, italic, code and links.
fn line(spans: &Line, th: &Theme, links: Option<&Cell<usize>>) -> AnyElement {
    let mut said = String::new();
    let mut marks = vec![];
    let mut leads = vec![];
    for span in spans {
        let at = said.len()..said.len() + span.text.len();
        said.push_str(&span.text);
        if at.is_empty() {
            continue;
        }
        let mut style = HighlightStyle::default();
        if span.bold {
            style.font_weight = Some(FontWeight::BOLD);
        }
        if span.italic {
            style.font_style = Some(FontStyle::Italic);
        }
        if span.strike {
            style.strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: None });
        }
        if span.code {
            style.background_color = Some(th.tint2);
        }
        if span.image {
            style.color = Some(th.dim);
        }
        if let Some(url) = &span.link {
            style.color = Some(th.accent);
            style.underline = Some(UnderlineStyle { thickness: px(1.), color: Some(th.accent.opacity(0.45)), wavy: false });
            leads.push((at.clone(), url.clone()));
        }
        marks.push((at, style));
    }
    let styled = StyledText::new(said).with_highlights(marks);
    match links {
        Some(count) if !leads.is_empty() => {
            count.set(count.get() + 1);
            let (ranges, urls): (Vec<_>, Vec<_>) = leads.into_iter().unzip();
            InteractiveText::new(("link", count.get()), styled).on_click(ranges, move |n, _, cx| cx.open_url(&urls[n])).into_any_element()
        }
        _ => styled.into_any_element(),
    }
}

fn plain(spans: &Line) -> usize {
    spans.iter().map(|span| span.text.chars().count()).sum()
}

/// A page of Markdown. `size` is the size of its running text. With `links`, the links on it open.
pub fn markdown(blocks: &[Block], size: f32, th: &Theme, links: Option<&Cell<usize>>) -> Vec<AnyElement> {
    blocks.iter().enumerate().map(|(n, one)| block(one, n == 0, size, th, links)).collect()
}

/// One block of a page of Markdown. The first on a page has no room above it.
pub fn block(block: &Block, first: bool, size: f32, th: &Theme, links: Option<&Cell<usize>>) -> AnyElement {
    let em = |n: f32| px(n * size);
    let scale = size / 15.;
    match block {
            Block::Heading(level, spans) => {
                let grow = [1.8, 1.35, 1.12, 1., 1., 1.][usize::from(*level).clamp(1, 6) - 1];
                div()
                    .when(!first, |el| el.mt(em(1.6 * grow * 0.6)))
                    .mb(em(0.5 * grow))
                    .text_size(em(grow))
                    .line_height(em(grow * 1.2))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(line(spans, th, links))
                    .into_any_element()
            }
            Block::Para(spans) => div().mb(em(1.)).child(line(spans, th, links)).into_any_element(),
            Block::Code { text: source, lang } => {
                let lines = code_lines(source, text::mode(lang));
                div().mb(em(1.)).px(px(14. * scale)).py(px(12. * scale)).rounded(px(8. * scale)).bg(th.tint).overflow_hidden().child(code(&lines, 12.5 * scale, th)).into_any_element()
            }
            Block::Rule => div().my(em(2.)).h(px(1.)).bg(th.line).into_any_element(),
            Block::Quote(inside) => div().mb(em(1.)).pl(px(14. * scale)).border_l_2().border_color(th.line).text_color(th.dim).children(markdown(inside, size, th, links)).into_any_element(),
            Block::Table { head, rows } => {
                let small = size * 0.92;
                let widths: Vec<f32> = (0..head.len())
                    .map(|c| {
                        let most = rows.iter().map(|row| plain(&row[c])).chain([plain(&head[c])]).max().unwrap_or(0).clamp(4, 44);
                        // Wide enough for the head, which is set heavier than the rows.
                        most as f32 * small * 0.62 + 16. * scale
                    })
                    .collect();
                let row = |cells: &[Line], top: bool| {
                    div()
                        .flex()
                        .py(px(5. * scale))
                        .border_b_1()
                        .border_color(if top { th.faint } else { th.line })
                        .when(top, |row| row.font_weight(FontWeight::SEMIBOLD))
                        .children(cells.iter().zip(&widths).map(|(cell, width)| div().flex_none().w(px(*width)).pr(px(16. * scale)).when(top, |cell| cell.whitespace_nowrap()).child(line(cell, th, links))))
                };
                div().mb(em(1.)).flex().flex_col().items_start().text_size(px(small)).child(row(head, true)).children(rows.iter().map(|cells| row(cells, false))).into_any_element()
            }
            Block::List { ordered, items } => div()
                .mb(em(1.))
                .flex()
                .flex_col()
                .gap(em(0.2))
                .children(items.iter().enumerate().map(|(n, entry)| {
                    let mark = match entry.task {
                        Some(done) => div()
                            .mt(em(0.42))
                            .size(em(0.82))
                            .rounded(px(3. * scale))
                            .border_1()
                            .border_color(if done { th.accent } else { th.dim })
                            .when(done, |mark| mark.bg(th.accent))
                            .into_any_element(),
                        None if *ordered => div().text_color(th.dim).child(format!("{}.", n + 1)).into_any_element(),
                        None => div().text_color(th.dim).child("•").into_any_element(),
                    };
                    let inside = markdown(&entry.inside, size, th, links);
                    div()
                        .flex()
                        .items_start()
                        .child(div().flex_none().w(em(1.4)).child(mark))
                        .child(div().flex_1().min_w_0().flex().flex_col().child(line(&entry.line, th, links)).when(!inside.is_empty(), |el| el.child(div().mt(em(0.2)).mb(em(-1.)).children(inside))))
                }))
                .into_any_element(),
    }
}

/// How a cover is to be drawn besides what it shows.
#[derive(Clone, Copy, Default)]
pub struct How {
    /// The pointer is over it.
    pub up: bool,
    /// It is the copy that follows the pointer.
    pub carried: bool,
    /// What is being carried will go into it.
    pub target: bool,
}

pub struct Look<'a> {
    pub th: &'a Theme,
    pub covers: &'a Covers,
    pub docs: &'a Docs,
}

impl Look<'_> {
    fn picture(&self, it: &Item) -> Option<&Cover> {
        self.covers.get(&it.head?)
    }
}

/// A small picture of a thing in a folder, on the folder's card.
fn thumb(it: &Item, kind: Kind, f: Frame, look: &Look) -> Div {
    let th = look.th;
    let k = (f.w / 240.) as f32;
    let frame = div().absolute().left(px(f.left as f32)).top(px(f.top as f32)).w(px(f.w as f32)).h(px(f.h as f32)).overflow_hidden();
    if kind == Kind::Folder {
        return frame.rounded(px(20. * k)).bg(th.tint2);
    }
    let frame = frame.rounded(px(10. * k)).bg(th.page).shadow(th.card(k * 1.6, false));
    match look.picture(it) {
        Some(Cover::Ready(image)) if kind.drawn() => frame.child(img(image.clone()).size_full().object_fit(ObjectFit::Cover).rounded(px(10. * k))),
        // Text is a few lines.
        _ if kind.texty() => frame.children((0..4).map(|n| div().absolute().left(px(26. * k)).top(px((30. + 38. * n as f32) * k)).w(px([120., 96., 132., 84.][n] * k)).h(px(8. * k)).rounded(px(2. * k)).bg(th.bar))),
        _ => frame,
    }
}

/// The first of a text file, drawn at half size on its card.
fn mini(it: &Item, w: f32, h: f32, k: f32, look: &Look) -> Div {
    let th = look.th;
    let s = 0.5 * k;
    let page = div().absolute().left_0().top_0().w(px(w)).h(px(h)).pt(px(14. * k)).px(px(15. * k)).overflow_hidden().text_color(th.ink);
    // From far away the letters would be specks, and lines stand for them.
    if 11.5 * s < 1.7 {
        return page.children((0..6).map(|n| div().mb(px(9. * k)).w(px([150., 190., 120., 170., 140., 90.][n] * k)).h(px(5. * k)).rounded(px(2. * k)).bg(th.bar)));
    }
    let body = match it.head.and_then(|head| look.docs.get(&head)).map(|doc| &**doc) {
        Some(Doc::Code(lines)) => code(&lines[..lines.len().min(44)], 11.5 * s, th),
        Some(Doc::Text(lines)) => div().text_size(px(12.5 * s)).line_height(px(12.5 * s * 1.6)).font_family(MONO).children(lines.iter().take(44).map(|line| div().min_h(px(12.5 * s * 1.6)).child(line.text.clone()))),
        Some(Doc::Md(blocks)) => div().text_size(px(14. * s)).line_height(px(14. * s * 1.65)).children(markdown(&blocks[..blocks.len().min(16)], 14. * s, th, None)),
        Some(Doc::Table { rows, numeric, chars, .. }) => {
            let size = 12. * s;
            let cols = chars.len().min(5);
            let widths = column_widths(&chars[..cols], size);
            div().font_family(MONO).text_size(px(size)).line_height(px(size * 1.4)).flex().flex_col().items_start().children(rows.iter().take(11).enumerate().map(|(n, row)| table_row(row, &widths, numeric, n == 0, None, size, th)))
        }
        None => div(),
    };
    let fade = div().absolute().left_0().right_0().bottom_0().h(px(h * 0.3)).bg(linear_gradient(180., linear_color_stop(th.page.opacity(0.), 0.), linear_color_stop(th.page, 1.)));
    page.child(body).child(fade)
}

/// A file's kind in letters, for a file with nothing to show.
pub fn slab(it: &Item, k: f32, th: &Theme) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6. * k))
        .child(div().text_size(px(22. * k)).line_height(px(24. * k)).font_weight(FontWeight::SEMIBOLD).text_color(th.ink).child(ext(&it.name).to_uppercase()))
        .child(div().text_size(px(12. * k)).line_height(px(16. * k)).text_color(th.dim).child(bytes(it.size)))
}

/// A cover `w` by `h`, drawn `k` times its size. `inside` is what a folder's card shows of what is
/// in it, placed from the cover's own corner.
pub fn cover(it: &Item, kind: Kind, w: f32, h: f32, k: f32, inside: &[(&Item, Kind, Frame)], look: &Look, how: How) -> Div {
    let th = look.th;
    let frame = div().relative().flex_none().w(px(w)).h(px(h));
    if kind == Kind::Folder {
        // A folder is a clearing on the board. Its card shows what is in it from far away.
        let fill = if how.target { th.accent.opacity(0.14) } else if how.up || how.carried { th.tint2 } else { th.tint };
        return frame.rounded(px(20. * k)).bg(fill).overflow_hidden().children(inside.iter().map(|(it, kind, f)| thumb(it, *kind, *f, look)));
    }
    let radius = px(10. * k);
    let mut shadow = if how.carried { th.carried(k) } else { th.card(k, how.up) };
    if how.target {
        // A ring a little way off the cover.
        shadow.push(gpui::BoxShadow { color: th.accent, offset: gpui::point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(5. * k) });
        shadow.push(gpui::BoxShadow { color: th.paper, offset: gpui::point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(3. * k) });
    }
    let frame = frame.rounded(radius).bg(th.page).shadow(shadow);
    match look.picture(it) {
        Some(Cover::Ready(image)) if kind.drawn() => frame.child(img(image.clone()).size_full().object_fit(ObjectFit::Cover).rounded(radius)).when(kind == Kind::Video, |frame| {
            frame.child(div().absolute().left(px(10. * k)).bottom(px(8. * k)).text_size(px(13. * k)).line_height(px(14. * k)).text_color(gpui::white()).child("▶"))
        }),
        // Its picture is on its way.
        None if kind.drawn() => frame,
        _ if kind.texty() => frame.overflow_hidden().child(mini(it, w, h, k, look)),
        _ => frame.child(slab(it, k, th)),
    }
}
