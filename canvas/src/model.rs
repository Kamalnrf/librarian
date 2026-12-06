//! What the relay's HTTP API sends, and how the app words it.

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
pub struct Item {
    pub id: i64,
    pub parent: Option<i64>,
    pub name: String,
    pub kind: String,
    pub size: u64,
    pub mtime: i64,
    pub head: Option<i64>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub author: Option<String>,
    pub agent: bool,
    pub mime: String,
    pub cover: String,
    pub peek: Option<String>,
    pub count: i64,
    #[serde(default)]
    pub inside: Vec<Item>,
    pub path: Option<String>,
    pub snippet: Option<String>,
}

impl Item {
    pub fn id(&self) -> i64 {
        self.id
    }

    pub fn is_folder(&self) -> bool {
        self.kind == "folder"
    }

    /// The key of this file's cover: the cover of a version never changes.
    pub fn cover_key(&self) -> Option<(i64, i64)> {
        (self.cover == "image").then_some(()).and(self.head).map(|head| (self.id, head))
    }

    /// The few letters that stand in for a cover, such as ZIP.
    pub fn tag(&self) -> String {
        match self.name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() && (1..=5).contains(&ext.len()) => ext.to_uppercase(),
            _ => "FILE".into(),
        }
    }

    /// The line under the name.
    pub fn sub(&self, now: i64) -> String {
        if self.is_folder() {
            return plural(self.count, "item");
        }
        match (&self.author, self.agent) {
            (Some(author), true) => format!("by {author}"),
            _ => ago(self.mtime, now),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Inbox {
    pub id: i64,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Folder {
    pub folder: Item,
    pub crumbs: Vec<(i64, String)>,
    pub items: Vec<Item>,
    pub inbox: Option<Inbox>,
    pub files: i64,
    pub bytes: u64,
}

impl Folder {
    pub fn find(&self, id: i64) -> Option<&Item> {
        self.items.iter().chain(self.inbox.iter().flat_map(|inbox| &inbox.items)).find(|it| it.id == id)
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Version {
    pub id: i64,
    pub size: u64,
    pub author: String,
    pub agent: bool,
    pub device: String,
    pub created: i64,
    pub current: bool,
}

pub fn plural(n: i64, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}

/// How long ago a time was, in the largest unit that fits.
pub fn ago(then: i64, now: i64) -> String {
    let secs = (now - then).max(0);
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        86_400..2_592_000 => plural(secs / 86_400, "day") + " ago",
        // Older than a month reads better as a date.
        _ => librarian::ops::stamp(then)[..10].to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_use_the_largest_unit_that_fits() {
        let now = 1_800_000_000;
        assert_eq!(ago(now - 59, now), "just now");
        assert_eq!(ago(now - 60, now), "1 min ago");
        assert_eq!(ago(now - 7199, now), "1 h ago");
        assert_eq!(ago(now - 86_400, now), "1 day ago");
        assert_eq!(ago(now - 29 * 86_400, now), "29 days ago");
        assert_eq!(ago(now - 30 * 86_400, now), "2026-12-16");
    }

    #[test]
    fn a_cover_tag_is_the_extension_when_there_is_one() {
        let item = |name: &str| Item {
            id: 1,
            parent: None,
            name: name.into(),
            kind: "file".into(),
            size: 0,
            mtime: 0,
            head: Some(1),
            x: None,
            y: None,
            author: None,
            agent: false,
            mime: String::new(),
            cover: "none".into(),
            peek: None,
            count: 0,
            inside: vec![],
            path: None,
            snippet: None,
        };
        assert_eq!(item("archive.tar.gz").tag(), "GZ");
        assert_eq!(item(".gitignore").tag(), "FILE");
        assert_eq!(item("Makefile").tag(), "FILE");
        assert_eq!(item("notes.a-long-suffix").tag(), "FILE");
    }
}
