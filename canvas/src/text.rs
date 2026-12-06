//! Text files, read to be drawn as what they are: source with its words coloured, Markdown as a
//! page, a table as rows and columns. Nothing here trusts the file: it only ever becomes text.

use std::ops::Range;

/// How a language writes comments and quotes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `//` and `/* */`.
    Slash,
    /// The same, in languages where '…' holds one character.
    Slash1,
    Hash,
    Dash,
    Json,
    Markup,
}

/// The mode for a file's extension, for the languages that are coloured.
pub fn mode(ext: &str) -> Option<Mode> {
    Some(match ext.to_lowercase().as_str() {
        "rs" | "go" | "c" | "h" | "cpp" | "java" => Mode::Slash1,
        "swift" | "kt" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "css" | "scss" => Mode::Slash,
        "json" => Mode::Json,
        "py" | "sh" | "bash" | "zsh" | "toml" | "yaml" | "yml" | "rb" | "ini" | "conf" | "env" => Mode::Hash,
        "sql" | "lua" => Mode::Dash,
        "html" | "htm" | "xml" | "svg" => Mode::Markup,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Comment,
    String,
    /// A name in JSON: a string with a colon after it.
    Key,
    Number,
    /// A word most languages keep for themselves, or a tag.
    Word,
}

const WORDS: &str = " as async await break case catch class const continue def default defer do done echo elif else enum export extends false False fi finally fn for from func function if impl import in interface let local loop match mod mut new nil None null package pub return self static struct super switch then this throw trait true True try type typeof undefined use var void while with yield ";

fn wordy(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn find(s: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    s.get(from..)?.windows(what.len()).position(|w| w == what).map(|n| from + n)
}

fn line_end(s: &[u8], from: usize) -> usize {
    s[from..].iter().position(|b| *b == b'\n').map_or(s.len(), |n| from + n)
}

fn comment(s: &[u8], i: usize, mode: Mode) -> Option<usize> {
    let starts = |what: &[u8]| s[i..].starts_with(what);
    match mode {
        Mode::Slash | Mode::Slash1 if starts(b"//") => Some(line_end(s, i)),
        Mode::Slash | Mode::Slash1 if starts(b"/*") => find(s, i + 2, b"*/").map(|n| n + 2),
        Mode::Hash if starts(b"#") => Some(line_end(s, i)),
        Mode::Dash if starts(b"--") => Some(line_end(s, i)),
        Mode::Markup if starts(b"<!--") => find(s, i + 4, b"-->").map(|n| n + 3),
        _ => None,
    }
}

fn quoted(src: &str, i: usize, mode: Mode) -> Option<usize> {
    let s = src.as_bytes();
    let q = s[i];
    if q == b'\'' && mode == Mode::Slash1 {
        // One character, or one escaped character.
        let mut rest = src[i + 1..].chars();
        let first = rest.next()?;
        let len = match first {
            '\\' => 1 + rest.next().filter(|c| *c != '\n' && *c != '\r')?.len_utf8(),
            '\'' | '\n' => return None,
            // The page counts as JavaScript does, where a character outside the first plane is two.
            c if c.len_utf16() > 1 => return None,
            c => c.len_utf8(),
        };
        return (s.get(i + 1 + len) == Some(&b'\'')).then_some(i + 2 + len);
    }
    if !matches!(q, b'"' | b'\'' | b'`') {
        return None;
    }
    let mut at = i + 1;
    while at < s.len() {
        match s[at] {
            b'\\' if s.get(at + 1).is_some_and(|b| *b != b'\n' && *b != b'\r') => at += 2,
            b if b == q => return Some(at + 1),
            b'\\' => return None,
            // Only a `…` string goes over a line.
            b'\n' if q != b'`' => return None,
            _ => at += 1,
        }
    }
    None
}

fn number(s: &[u8], i: usize) -> Option<usize> {
    if !s[i].is_ascii_digit() || (i > 0 && wordy(s[i - 1])) {
        return None;
    }
    let ends = |at: usize| s.get(at).is_none_or(|b| !wordy(*b));
    let run = |mut at: usize, ok: fn(u8) -> bool| {
        while s.get(at).is_some_and(|b| ok(*b)) {
            at += 1;
        }
        at
    };
    if s[i] == b'0' && s.get(i + 1) == Some(&b'x') {
        let end = run(i + 2, |b| b.is_ascii_hexdigit() || b == b'_');
        if end > i + 2 && ends(end) {
            return Some(end);
        }
    }
    let digits = |at: usize| run(at, |b| b.is_ascii_digit() || b == b'_');
    let whole = digits(i + 1);
    let mut fraction = whole;
    if s.get(whole) == Some(&b'.') && s.get(whole + 1).is_some_and(u8::is_ascii_digit) {
        fraction = digits(whole + 2);
    }
    let power = |at: usize| {
        if !matches!(s.get(at), Some(b'e' | b'E')) {
            return at;
        }
        let sign = if matches!(s.get(at + 1), Some(b'+' | b'-')) { at + 2 } else { at + 1 };
        let end = run(sign, |b| b.is_ascii_digit());
        if end > sign { end } else { at }
    };
    // The longest way of reading it that ends where a word could not go on.
    [power(fraction), fraction, power(whole), whole].into_iter().find(|end| ends(*end))
}

fn word(s: &[u8], i: usize, mode: Mode) -> Option<(usize, bool)> {
    let run = |mut at: usize, ok: fn(u8) -> bool| {
        while s.get(at).is_some_and(|b| ok(*b)) {
            at += 1;
        }
        at
    };
    if mode == Mode::Markup {
        let name = if s[i..].starts_with(b"</") { i + 2 } else { i + 1 };
        if s[i] == b'<' && s.get(name).is_some_and(u8::is_ascii_alphabetic) {
            return Some((run(name + 1, |b| wordy(b) || b == b':' || b == b'-'), true));
        }
        return if s[i..].starts_with(b"/>") { Some((i + 2, true)) } else { (s[i] == b'>').then_some((i + 1, true)) };
    }
    if !(s[i].is_ascii_alphabetic() || s[i] == b'_' || s[i] == b'$') {
        return None;
    }
    let end = run(i + 1, |b| wordy(b) || b == b'$');
    let kept = std::str::from_utf8(&s[i..end]).is_ok_and(|w| WORDS.contains(&format!(" {w} ")));
    Some((end, kept))
}

/// The parts of a source file to colour, in order.
pub fn highlight(src: &str, mode: Mode) -> Vec<(Range<usize>, Tone)> {
    let s = src.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < s.len() {
        if let Some(end) = comment(s, i, mode) {
            out.push((i..end, Tone::Comment));
            i = end;
        } else if let Some(end) = quoted(src, i, mode) {
            let after = &s[end..s.len().min(end + 8)];
            let named = mode == Mode::Json && after.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b':');
            out.push((i..end, if named { Tone::Key } else { Tone::String }));
            i = end;
        } else if let Some(end) = number(s, i) {
            out.push((i..end, Tone::Number));
            i = end;
        } else if let Some((end, kept)) = word(s, i, mode) {
            if kept {
                out.push((i..end, Tone::Word));
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// A run of text in a line of Markdown, and how it is set.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// Where it leads: only ever the web or an email address.
    pub link: Option<String>,
    /// It stands for a picture, which is named and not fetched.
    pub image: bool,
}

pub type Line = Vec<Span>;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// A task, and whether it is done.
    pub task: Option<bool>,
    pub line: Line,
    /// Lists inside this one.
    pub inside: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Line),
    Para(Line),
    Code { text: String, lang: String },
    Rule,
    Quote(Vec<Block>),
    Table { head: Vec<Line>, rows: Vec<Vec<Line>> },
    List { ordered: bool, items: Vec<Entry> },
}

const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const STRIKE: u8 = 4;

#[derive(Clone, Copy, PartialEq)]
enum Ch {
    C(char, u8),
    /// Something already made, such as code or a link, which later passes leave alone.
    Kept(usize, u8),
}

impl Ch {
    fn is(&self, c: char) -> bool {
        matches!(self, Ch::C(x, _) if *x == c)
    }

    fn char(&self) -> Option<char> {
        match self {
            Ch::C(c, _) => Some(*c),
            Ch::Kept(..) => None,
        }
    }

    fn with(self, style: u8) -> Ch {
        match self {
            Ch::C(c, s) => Ch::C(c, s | style),
            Ch::Kept(n, s) => Ch::Kept(n, s | style),
        }
    }
}

fn plain(chars: &[Ch], kept: &[Span]) -> String {
    chars.iter().map(|c| match c {
        Ch::C(c, _) => c.to_string(),
        Ch::Kept(n, _) => kept[*n].text.clone(),
    }).collect()
}

/// The end of a run of characters `ok` allows, starting at `from`.
fn run(chars: &[Ch], from: usize, ok: impl Fn(char) -> bool) -> usize {
    let mut at = from;
    while chars.get(at).is_some_and(|c| c.char().is_none_or(&ok)) {
        at += 1;
    }
    at
}

fn web(url: &str) -> bool {
    let low = url.to_lowercase();
    low.starts_with("http://") || low.starts_with("https://") || low.starts_with("mailto:")
}

/// `[label](url)` or `![alt](url)` starting at the `[`: the end of the label, the address, and
/// where it all ends.
fn bracketed(chars: &[Ch], open: usize, may_be_empty: bool) -> Option<(usize, String, usize)> {
    let close = run(chars, open + 1, |c| c != ']');
    if !chars.get(close)?.is(']') || !chars.get(close + 1)?.is('(') || (close == open + 1 && !may_be_empty) {
        return None;
    }
    let url_end = run(chars, close + 2, |c| c != ')' && !c.is_whitespace());
    let end = run(chars, url_end, |c| c != ')');
    if !chars.get(end)?.is(')') || (url_end == close + 2 && !may_be_empty) {
        return None;
    }
    Some((close, chars[close + 2..url_end].iter().filter_map(Ch::char).collect(), end + 1))
}

/// Takes the marks around `inner` away and sets what was between them.
fn styled(chars: &[Ch], open: usize, marks: usize, close: usize, style: u8, out: &mut Vec<Ch>) {
    out.extend(chars[open + marks..close].iter().map(|c| c.with(style)));
}

fn pass(chars: Vec<Ch>, at: impl Fn(&[Ch], usize) -> Option<(usize, usize, usize, u8)>) -> Vec<Ch> {
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        match at(&chars, i) {
            // From, the length of each mark, the start of the closing mark, and the style.
            Some((from, marks, close, style)) => {
                out.extend_from_slice(&chars[i..from]);
                styled(&chars, from, marks, close, style, &mut out);
                i = close + marks;
            }
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

fn pair(chars: &[Ch], i: usize, mark: char, style: u8) -> Option<(usize, usize, usize, u8)> {
    if !(chars[i].is(mark) && chars.get(i + 1)?.is(mark)) {
        return None;
    }
    let close = run(chars, i + 2, |c| c != mark);
    (close > i + 2 && chars.get(close)?.is(mark) && chars.get(close + 1)?.is(mark)).then_some((i, 2, close, style))
}

/// `*so*` or `_so_`, where the mark does not follow a letter and what it opens is not a space.
fn single(chars: &[Ch], i: usize, mark: char) -> Option<(usize, usize, usize, u8)> {
    let wordy = |c: &Ch| c.char().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    // The mark is found at the character before it, so that character is kept as it is.
    let (from, before) = if i == 0 && chars[0].is(mark) { (0, None) } else { (i + 1, Some(&chars[i])) };
    if !chars.get(from)?.is(mark) || before.is_some_and(|b| wordy(b) || b.is(mark)) {
        return None;
    }
    let first = chars.get(from + 1)?;
    if first.is(mark) || first.char().is_some_and(char::is_whitespace) {
        return None;
    }
    let close = run(chars, from + 1, |c| c != mark);
    if !chars.get(close)?.is(mark) || (mark == '_' && chars.get(close + 1).is_some_and(wordy)) {
        return None;
    }
    Some((from, 1, close, ITALIC))
}

/// One line of Markdown as runs of text.
pub fn inline(text: &str) -> Line {
    let mut kept: Vec<Span> = vec![];
    let mut chars: Vec<Ch> = text.chars().map(|c| Ch::C(c, 0)).collect();
    fn keep(kept: &mut Vec<Span>, span: Span, out: &mut Vec<Ch>) {
        kept.push(span);
        out.push(Ch::Kept(kept.len() - 1, 0));
    }
    // Code first, so nothing inside it is read as anything else.
    let mut out = vec![];
    let mut i = 0;
    while i < chars.len() {
        let close = run(&chars, i + 1, |c| c != '`');
        if chars[i].is('`') && close > i + 1 && close < chars.len() {
            keep(&mut kept, Span { text: plain(&chars[i + 1..close], &[]), code: true, ..Default::default() }, &mut out);
            i = close + 1;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    chars = std::mem::take(&mut out);
    // Pictures are named, not fetched.
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is('!') && chars.get(i + 1).is_some_and(|c| c.is('[')) {
            if let Some((close, _, end)) = bracketed(&chars, i + 1, true) {
                let alt = plain(&chars[i + 2..close], &kept);
                keep(&mut kept, Span { text: if alt.is_empty() { "image".into() } else { alt }, image: true, ..Default::default() }, &mut out);
                i = end;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    chars = std::mem::take(&mut out);
    // Links. One that leads nowhere a window may go is only its words.
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is('[') {
            if let Some((close, url, end)) = bracketed(&chars, i, false) {
                if web(&url) {
                    // A link around one piece of code or one picture is still that, and leads somewhere.
                    let span = match chars[i + 1..close] {
                        [Ch::Kept(n, _)] => kept[n].clone(),
                        _ => Span { text: plain(&chars[i + 1..close], &kept), ..Default::default() },
                    };
                    keep(&mut kept, Span { link: Some(url), ..span }, &mut out);
                } else {
                    out.extend_from_slice(&chars[i + 1..close]);
                }
                i = end;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    chars = std::mem::take(&mut out);
    // An address written out is a link to itself, without the full stop that ends the sentence.
    let mut i = 0;
    while i < chars.len() {
        let rest: String = chars[i..].iter().take(8).map(|c| c.char().unwrap_or(' ')).collect();
        let starts = i == 0 || chars[i - 1].char().is_some_and(|c| c.is_whitespace() || c == '(');
        let scheme = if rest.starts_with("https://") { 8 } else if rest.starts_with("http://") { 7 } else { 0 };
        if starts && scheme > 0 {
            let mut end = run(&chars, i + scheme, |c| !c.is_whitespace() && c != '<');
            while end > i + scheme && chars[end - 1].char().is_none_or(|c| ".,;:!?)]".contains(c)) {
                end -= 1;
            }
            if end > i + scheme && chars[i..end].iter().all(|c| c.char().is_some()) {
                let url = plain(&chars[i..end], &kept);
                keep(&mut kept, Span { text: url.clone(), link: Some(url), ..Default::default() }, &mut out);
                i = end;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    chars = out;
    chars = pass(chars, |c, i| pair(c, i, '*', BOLD).or_else(|| pair(c, i, '_', BOLD)));
    chars = pass(chars, |c, i| single(c, i, '*'));
    chars = pass(chars, |c, i| single(c, i, '_'));
    chars = pass(chars, |c, i| pair(c, i, '~', STRIKE));
    let mut line: Line = vec![];
    for ch in chars {
        let (mut span, style) = match ch {
            Ch::C(c, style) => (Span { text: c.to_string(), ..Default::default() }, style),
            Ch::Kept(n, style) => (kept[n].clone(), style),
        };
        span.bold = style & BOLD != 0;
        span.italic = style & ITALIC != 0;
        span.strike = style & STRIKE != 0;
        match line.last_mut() {
            Some(last) if !matches!(ch, Ch::Kept(..)) && !last.code && !last.image && last.link.is_none() && (last.bold, last.italic, last.strike) == (span.bold, span.italic, span.strike) => {
                last.text.push_str(&span.text)
            }
            _ => line.push(span),
        }
    }
    line
}

/// `- item`, `* item`, `+ item`, `1. item` or `1) item`: how far in it is, whether it is numbered,
/// and what it says.
fn item(line: &str) -> Option<(usize, bool, &str)> {
    let rest = line.trim_start();
    let indent = line.len() - rest.len();
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let (numbered, after) = if digits > 0 && matches!(rest.as_bytes().get(digits), Some(b'.' | b')')) {
        (true, &rest[digits + 1..])
    } else if rest.starts_with(['-', '*', '+']) {
        (false, &rest[1..])
    } else {
        return None;
    };
    let said = after.trim_start();
    (said.len() < after.len()).then_some((indent, numbered, said))
}

fn list(lines: &[&str], at: usize) -> (Block, usize) {
    let (base, ordered, _) = item(lines[at]).unwrap_or_default();
    let mut found: Vec<(String, Vec<Block>)> = vec![];
    let mut i = at;
    while i < lines.len() {
        let l = lines[i];
        match item(l) {
            Some((indent, ..)) if indent < base => break,
            Some((indent, ..)) if indent > base + 1 && !found.is_empty() => {
                let (inner, next) = list(lines, i);
                if let Some(last) = found.last_mut() {
                    last.1.push(inner);
                }
                i = next;
            }
            Some((_, _, said)) => {
                found.push((said.to_string(), vec![]));
                i += 1;
            }
            None if !l.trim().is_empty() && l.starts_with(char::is_whitespace) && !found.is_empty() => {
                // A line set in under an item goes on with it.
                if let Some(last) = found.last_mut() {
                    last.0 = format!("{} {}", last.0, l.trim());
                }
                i += 1;
            }
            None if l.trim().is_empty() && lines.get(i + 1).and_then(|next| item(next)).is_some_and(|(indent, ..)| indent >= base) => i += 1,
            None => break,
        }
    }
    let items = found
        .into_iter()
        .map(|(said, inside)| {
            let task = ["[ ] ", "[x] ", "[X] "].iter().find(|mark| said.starts_with(**mark) && !said[4..].trim_start().is_empty());
            match task {
                Some(mark) => Entry { task: Some(*mark != "[ ] "), line: inline(said[4..].trim_start()), inside },
                None => Entry { task: None, line: inline(&said), inside },
            }
        })
        .collect();
    (Block::List { ordered, items }, i)
}

fn fence(line: &str) -> Option<(&'static str, String)> {
    let rest = line.trim_start();
    let mark = ["```", "~~~"].into_iter().find(|mark| rest.starts_with(mark))?;
    let lang = rest[3..].trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-')).collect();
    Some((mark, lang))
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    let rest = &line[level..];
    if !(1..=6).contains(&level) || !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some((level as u8, rest.trim().trim_end_matches('#').trim_end()))
}

fn rule(line: &str) -> bool {
    let marks: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3 && matches!(marks[0], '-' | '*' | '_') && marks.iter().all(|c| *c == marks[0])
}

fn cells(row: &str) -> Vec<&str> {
    let row = row.trim();
    let row = row.strip_prefix('|').unwrap_or(row);
    row.strip_suffix('|').unwrap_or(row).split('|').map(str::trim).collect()
}

/// The line under a table's head: `---|:--:|---`.
fn ruled(line: &str) -> bool {
    line.contains('-') && cells(line).iter().all(|cell| {
        let dashes = cell.strip_prefix(':').unwrap_or(cell);
        let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
        dashes.len() >= 2 && dashes.bytes().all(|b| b == b'-')
    })
}

/// A Markdown file as the blocks of a page.
pub fn markdown(source: &str) -> Vec<Block> {
    let source = source.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = source.split('\n').collect();
    let mut out = vec![];
    let mut para: Vec<&str> = vec![];
    fn flush(para: &mut Vec<&str>, out: &mut Vec<Block>) {
        if !para.is_empty() {
            out.push(Block::Para(inline(&para.join(" "))));
            para.clear();
        }
    }
    let mut i = 0;
    // What a file says about itself at its top is shown as it is written.
    if lines[0] == "---" {
        if let Some(end) = lines.iter().skip(1).position(|l| *l == "---") {
            out.push(Block::Code { text: lines[1..=end].join("\n"), lang: String::new() });
            i = end + 2;
        }
    }
    while i < lines.len() {
        let l = lines[i];
        if let Some((mark, lang)) = fence(l) {
            flush(&mut para, &mut out);
            let end = (i + 1..lines.len()).find(|n| lines[*n].trim().starts_with(mark)).unwrap_or(lines.len());
            out.push(Block::Code { text: lines[i + 1..end].join("\n"), lang });
            i = end + 1;
        } else if let Some((level, said)) = heading(l) {
            flush(&mut para, &mut out);
            out.push(Block::Heading(level, inline(said)));
            i += 1;
        } else if rule(l) {
            flush(&mut para, &mut out);
            out.push(Block::Rule);
            i += 1;
        } else if l.trim_start().starts_with('>') {
            flush(&mut para, &mut out);
            let mut quote = vec![];
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                let said = &lines[i].trim_start()[1..];
                quote.push(said.strip_prefix(char::is_whitespace).unwrap_or(said));
                i += 1;
            }
            out.push(Block::Quote(markdown(&quote.join("\n"))));
        } else if l.contains('|') && lines.get(i + 1).is_some_and(|next| ruled(next)) {
            flush(&mut para, &mut out);
            let head: Vec<Line> = cells(l).into_iter().map(inline).collect();
            let mut rows = vec![];
            i += 2;
            while i < lines.len() && lines[i].contains('|') {
                let row = cells(lines[i]);
                rows.push((0..head.len()).map(|n| inline(row.get(n).copied().unwrap_or(""))).collect());
                i += 1;
            }
            out.push(Block::Table { head, rows });
        } else if item(l).is_some() {
            flush(&mut para, &mut out);
            let (block, next) = list(&lines, i);
            out.push(block);
            i = next;
        } else {
            if l.trim().is_empty() { flush(&mut para, &mut out) } else { para.push(l.trim()) }
            i += 1;
        }
    }
    flush(&mut para, &mut out);
    out
}

/// A table's rows. The separator is whichever of comma, semicolon, tab and bar the first line has
/// most of. Stops after `limit` rows and says so.
pub fn table(text: &str, limit: usize) -> (Vec<Vec<String>>, bool) {
    let first = text.split('\n').next().unwrap_or("");
    let by = [',', ';', '\t', '|'].into_iter().rev().max_by_key(|c| first.matches(*c).count()).unwrap_or(',');
    let mut rows = vec![];
    let mut row: Vec<String> = vec![];
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if quoted {
            if ch != '"' {
                cell.push(ch);
            } else if chars.peek() == Some(&'"') {
                cell.push('"');
                chars.next();
            } else {
                quoted = false;
            }
        } else if ch == '"' && cell.is_empty() {
            quoted = true;
        } else if ch == by {
            row.push(std::mem::take(&mut cell));
        } else if ch == '\n' || ch == '\r' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut cell));
            if row.len() > 1 || !row[0].is_empty() {
                rows.push(std::mem::take(&mut row));
            }
            row.clear();
            if rows.len() > limit {
                return (rows, true);
            }
        } else {
            cell.push(ch);
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    (rows, false)
}

/// Whether a cell holds a number, as a table sets those to the right: digits with their points,
/// commas and spaces, with a minus before or a percent sign after.
fn numeric(cell: &str) -> bool {
    let cell = cell.strip_prefix('-').unwrap_or(cell);
    let cell = cell.strip_suffix('%').unwrap_or(cell);
    !cell.is_empty() && cell.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',' || c.is_whitespace())
}

/// One entry for each column a table is drawn with, at most `most`: whether it holds only numbers.
pub fn columns(rows: &[Vec<String>], most: usize) -> Vec<bool> {
    let width = rows.iter().take(60).map(Vec::len).max().unwrap_or(0).min(most);
    (0..width)
        .map(|c| {
            let mut sample = rows.iter().skip(1).take(200).filter_map(|r| r.get(c)).filter(|v| !v.is_empty()).peekable();
            sample.peek().is_some() && sample.all(|v| numeric(v))
        })
        .collect()
}

/// The relay sends the first 700 characters of a text file. A cut ends mid-line, so the half line goes.
pub fn whole(peek: &str) -> &str {
    // Counted as the web page counts them, so both cut the same peek at the same place.
    let units = |text: &str| text.encode_utf16().count();
    match peek.rfind('\n') {
        Some(end) if units(peek) >= 700 && units(&peek[..end]) > 200 => &peek[..end],
        _ => peek,
    }
}
