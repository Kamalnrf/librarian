//! The eight operations a person or an agent runs against the library.
//!
//! Each is defined once. Its arguments are a struct that clap reads as command-line arguments and
//! schemars turns into the MCP tool's schema, and its result is Markdown, the same from both.

use clap::{Args, Subcommand};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::library::{Caller, Commit, Error, INBOX, Item, Library, Result, Version};

fn top() -> String {
    "/".into()
}
fn one() -> usize {
    1
}
fn ten() -> usize {
    10
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ListArgs {
    /// Folder to list, such as "/Goa trip". Omit for the top of the library.
    #[arg(default_value = "/")]
    #[serde(default = "top")]
    pub path: String,
    /// Page of entries to return, starting at 1. Each page holds 50.
    #[arg(long, default_value_t = 1)]
    #[serde(default = "one")]
    pub page: usize,
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ReadArgs {
    /// Path of the file, such as "/Inbox/plan.md".
    pub path: String,
    /// An earlier version number from `history`. Omit for the newest version.
    #[arg(long)]
    pub version: Option<i64>,
    /// Page of the text to return, starting at 1.
    #[arg(long, default_value_t = 1)]
    #[serde(default = "one")]
    pub page: usize,
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SearchArgs {
    /// Words to look for in file names and file text, such as "tax return 2026". Every word must match.
    pub query: String,
    /// Only search inside this folder, such as "/Goa trip". Omit to search the whole library.
    #[arg(long)]
    pub path: Option<String>,
    /// Most results to return.
    #[arg(long, default_value_t = 10)]
    #[serde(default = "ten")]
    pub limit: usize,
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
pub struct WriteArgs {
    /// The complete text of the file. On the command line, "-" reads it from standard input.
    pub content: String,
    /// Where to save it, such as "/Projects/plan.md". Missing folders are created. Omit to put it in the Inbox under a name taken from its first line.
    #[arg(long)]
    pub path: Option<String>,
    /// The version number this write replaces, as `read` reported it. Needed when the file already exists.
    #[arg(long)]
    pub base: Option<i64>,
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MoveArgs {
    /// Path of the file or folder to move, such as "/Inbox/plan.md".
    pub from: String,
    /// Its new path, such as "/Projects/plan.md", or a folder ending in "/" to keep its name.
    pub to: String,
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
pub struct DeleteArgs {
    /// Path of the file or folder to delete, such as "/Inbox/old-notes.md".
    pub path: String,
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
pub struct HistoryArgs {
    /// Path of the file, such as "/Projects/plan.md".
    pub path: String,
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestoreArgs {
    /// Path of the file or folder, such as "/Projects/plan.md". A deleted item keeps the path it had.
    pub path: String,
    /// A version number from `history` to make current again. Omit to only bring back a deleted item.
    #[arg(long)]
    pub version: Option<i64>,
}

#[derive(Subcommand, Debug, Serialize, Deserialize)]
#[serde(tag = "op", content = "args", rename_all = "lowercase")]
pub enum Op {
    /// List a folder
    List(ListArgs),
    /// Print a file's text, or its details when it is not text
    Read(ReadArgs),
    /// Search file names and file text
    Search(SearchArgs),
    /// Save text as a file or as a new version of one
    Write(WriteArgs),
    /// Move or rename a file or folder
    Move(MoveArgs),
    /// Delete a file or folder; `restore` brings it back
    Delete(DeleteArgs),
    /// List a file's versions
    History(HistoryArgs),
    /// Bring back a deleted item or an earlier version
    Restore(RestoreArgs),
}

pub fn run(lib: &Library, op: Op, who: &Caller) -> Result<String> {
    match op {
        Op::List(a) => list(lib, &a.path, a.page),
        Op::Read(a) => read(lib, a),
        Op::Search(a) => search(lib, a),
        Op::Write(a) => write(lib, a, who),
        Op::Move(a) => mv(lib, a),
        Op::Delete(a) => delete(lib, a),
        Op::History(a) => history(lib, a),
        Op::Restore(a) => restore(lib, a, who),
    }
}

const LIST_PAGE: usize = 50;
/// A page of `read` output, in characters, kept small enough to sit in an agent's context.
const READ_PAGE: usize = 16_000;

fn list(lib: &Library, path: &str, page: usize) -> Result<String> {
    let folder = lib.resolve(path, false)?;
    let path = folder.path.clone().unwrap_or_default();
    if folder.kind != "folder" {
        return Err(Error::Invalid(format!("{path} is a file. Use read to see it.")));
    }
    let mut items = lib.children(folder.id)?;
    items.sort_by_key(|it| (it.kind != "folder", it.name.to_lowercase()));
    let mut out = format!("# {path}\n{}\n", count(items.len(), "item"));
    if items.is_empty() {
        return Ok(out);
    }
    let pages = items.len().div_ceil(LIST_PAGE);
    let page = page.clamp(1, pages);
    out.push_str("\n| Name | Kind | Size | Changed | Added by |\n|---|---|---|---|---|\n");
    for it in items.iter().skip((page - 1) * LIST_PAGE).take(LIST_PAGE) {
        let (name, kind, size) = if it.kind == "folder" {
            (format!("{}/", it.name), "folder".to_string(), count(it.count as usize, "item"))
        } else {
            (it.name.clone(), it.mime.clone(), bytes(it.size))
        };
        out.push_str(&format!("| {} | {kind} | {size} | {} | {} |\n", cell(&name), stamp(it.mtime), cell(&by(it))));
    }
    out.push_str(&more(page, pages));
    Ok(out)
}

fn read(lib: &Library, a: ReadArgs) -> Result<String> {
    let it = lib.resolve(&a.path, false)?;
    if it.kind == "folder" {
        return list(lib, &a.path, a.page);
    }
    let path = it.path.clone().unwrap_or_default();
    let v = lib.version(a.version.or(it.head).unwrap_or(0))?;
    if v.node != it.id {
        return Err(Error::NotFound(format!("Version {} of {path}", v.id)));
    }
    let newest = if v.current { "the newest version" } else { "an earlier version" };
    let mut out = format!(
        "# {path}\nVersion {}, {newest}. {}, {}, saved {} by {}.\n\n",
        v.id,
        it.mime,
        bytes(v.size),
        stamp(v.created),
        author(&v)
    );
    let fetch = format!("To get the file itself, run: librarian get {}", quote(&path));
    match lib.text(&it.name, &v, true) {
        Some(text) => {
            if it.mime == "application/pdf" {
                out.push_str(&format!("This is the text extracted from the PDF. {fetch}\n\n"));
            }
            let pages = paginate(&text);
            let page = a.page.clamp(1, pages.len().max(1));
            out.push_str(pages.get(page - 1).copied().unwrap_or(""));
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&more(page, pages.len()));
        }
        None => out.push_str(&format!("This file has no text to show. {fetch}\n")),
    }
    Ok(out)
}

fn search(lib: &Library, a: SearchArgs) -> Result<String> {
    let under = match &a.path {
        Some(path) => lib.resolve(path, false)?.path,
        None => None,
    };
    let limit = a.limit.clamp(1, 50);
    // One more than asked for, to know whether to say there are more.
    let mut found = lib.search(&a.query, under.as_deref(), limit + 1)?;
    let extra = found.len() > limit;
    found.truncate(limit);
    let place = under.map(|u| format!(" in {u}")).unwrap_or_default();
    if found.is_empty() {
        return Ok(format!("# Search: {}\nNothing{place} matches every word. Try fewer or different words.\n", a.query));
    }
    let mut out = format!("# Search: {}\n{}{place}\n\n", a.query, count(found.len(), "result"));
    for it in &found {
        let path = it.path.clone().unwrap_or_default();
        if it.kind == "folder" {
            out.push_str(&format!("- {path}/ (folder, {})\n", count(it.count as usize, "item")));
        } else {
            out.push_str(&format!("- {path} ({}, {}, {}, added by {})\n", it.mime, bytes(it.size), stamp(it.mtime), by(it)));
        }
        if let Some(snippet) = &it.snippet {
            out.push_str(&format!("  > {snippet}\n"));
        }
    }
    if extra {
        out.push_str(&format!("\nThere are more results. Raise limit above {limit} or add a word.\n"));
    }
    Ok(out)
}

fn write(lib: &Library, a: WriteArgs, who: &Caller) -> Result<String> {
    // A write with no file name never replaces anything: it takes a free name.
    let (path, unique) = match a.path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(path) if !path.ends_with('/') => (path.to_string(), false),
        Some(folder) => (format!("{folder}{}", title_name(&a.content)), true),
        None => (format!("/{INBOX}/{}", title_name(&a.content)), true),
    };
    let (parent, name) = lib.folder_for(&path)?;
    let blocks = lib.put_bytes(a.content.as_bytes())?;
    let done = lib.commit(Commit { parent, name, base: a.base, blocks, at: None, unique, replace: false }, who)?;
    let path = lib.path_of(done.id)?;
    Ok(match (done.changed, done.created) {
        (false, _) => format!("{path} already has exactly this content. It stays at version {}.\n", done.version),
        (true, true) => format!("Saved {path} as version {}, its first.\n", done.version),
        (true, false) => format!("Saved {path} as version {}. Earlier versions are in its history.\n", done.version),
    })
}

fn mv(lib: &Library, a: MoveArgs) -> Result<String> {
    let it = lib.resolve(&a.from, false)?;
    let from = it.path.clone().unwrap_or_default();
    let into = lib.resolve(&a.to, false).ok().filter(|dest| dest.kind == "folder" && dest.id != it.id);
    let (parent, name) = match into {
        Some(folder) => (folder.id, it.name.clone()),
        None if a.to.trim().ends_with('/') => lib.folder_for(&format!("{}{}", a.to.trim(), it.name))?,
        None => lib.folder_for(&a.to)?,
    };
    let moved = lib.mv(it.id, Some(parent), Some(&name), None)?;
    Ok(format!("Moved {from} to {}.\n", moved.path.unwrap_or_default()))
}

fn delete(lib: &Library, a: DeleteArgs) -> Result<String> {
    let it = lib.resolve(&a.path, false)?;
    let path = it.path.clone().unwrap_or_default();
    lib.delete(it.id)?;
    let inside = if it.kind == "folder" { format!(" and the {} in it", count(it.count as usize, "item")) } else { String::new() };
    Ok(format!("Deleted {path}{inside}. Nothing is erased: restore {} brings it back.\n", quote(&path)))
}

fn history(lib: &Library, a: HistoryArgs) -> Result<String> {
    let it = lib.resolve(&a.path, true)?;
    let path = it.path.clone().unwrap_or_default();
    if it.kind == "folder" {
        return Err(Error::Invalid(format!("{path} is a folder. Only files have versions.")));
    }
    let versions = lib.history(it.id)?;
    let deleted = if it.deleted.is_some() { " (deleted)" } else { "" };
    let mut out = format!("# History of {path}{deleted}\n{}, newest first\n\n", count(versions.len(), "version"));
    out.push_str("| Version | Size | Saved | By | Device |\n|---|---|---|---|---|\n");
    for v in &versions {
        let current = if v.current { " (current)" } else { "" };
        out.push_str(&format!("| {}{current} | {} | {} | {} | {} |\n", v.id, bytes(v.size), stamp(v.created), cell(&author(v)), cell(&v.device)));
    }
    Ok(out)
}

fn restore(lib: &Library, a: RestoreArgs, who: &Caller) -> Result<String> {
    let it = lib.resolve(&a.path, true)?;
    if it.deleted.is_none() && a.version.is_none_or(|v| Some(v) == it.head) {
        let path = it.path.unwrap_or_default();
        return Ok(format!("{path} is not deleted and is already at that version. Nothing changed.\n"));
    }
    let back = lib.restore(it.id, a.version, who)?;
    let path = back.path.clone().unwrap_or_default();
    let mut out = String::new();
    if it.deleted.is_some() {
        out.push_str(&format!("Brought back {path}.\n"));
    }
    if let Some(old) = a.version.filter(|v| Some(*v) != it.head) {
        out.push_str(&format!("{path} now has the content of version {old}, saved as version {}.\n", back.head.unwrap_or(0)));
    }
    Ok(out)
}

// Wording shared by the operations

fn by(it: &Item) -> String {
    match (&it.author, it.agent) {
        (Some(name), true) => format!("{name} (agent)"),
        (Some(name), false) => name.clone(),
        (None, _) => String::new(),
    }
}

fn author(v: &Version) -> String {
    if v.agent { format!("{} (agent)", v.author) } else { v.author.clone() }
}

fn count(n: usize, noun: &str) -> String {
    if n == 1 { format!("1 {noun}") } else { format!("{n} {noun}s") }
}

fn more(page: usize, pages: usize) -> String {
    match pages {
        0 | 1 => String::new(),
        _ if page < pages => format!("\nPage {page} of {pages}. Ask for page {} to continue.\n", page + 1),
        _ => format!("\nPage {page} of {pages}, the last.\n"),
    }
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if n < 1000 {
        return format!("{n} B");
    }
    let mut value = n as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if value < 9.95 { format!("{value:.1} {}", UNITS[unit]) } else { format!("{value:.0} {}", UNITS[unit]) }
}

/// Seconds since 1970 as `2026-11-18 01:30 UTC`. The civil-date arithmetic is Howard Hinnant's.
pub fn stamp(t: i64) -> String {
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02} UTC", secs / 3600, secs % 3600 / 60)
}

/// Splits text into pages of whole lines. A single line longer than a page is split inside.
fn paginate(text: &str) -> Vec<&str> {
    let mut pages = vec![];
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + READ_PAGE).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end < text.len() {
            if let Some(newline) = text[start..end].rfind('\n') {
                end = start + newline + 1;
            }
        }
        pages.push(&text[start..end]);
        start = end;
    }
    pages
}

/// A file name for text saved without one: its first line as a slug, such as `goa-trip-budget.md`.
fn title_name(content: &str) -> String {
    let line = content.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let words: Vec<String> = line
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(6)
        .map(str::to_lowercase)
        .collect();
    let mut slug = words.join("-");
    if slug.len() > 60 {
        slug = slug.chars().take(60).collect();
    }
    if slug.is_empty() {
        slug = "note".into();
    }
    // Text that starts like a known format keeps that format's extension.
    let ext = if content.trim_start().starts_with(['{', '[']) && serde_json::from_str::<serde_json::Value>(content).is_ok() {
        "json"
    } else {
        "md"
    };
    format!("{slug}.{ext}")
}
