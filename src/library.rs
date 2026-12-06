//! The library: a file tree with every version in SQLite, and file contents as blocks on disk.
//!
//! Everything the relay owns lives in one data folder, so copying that folder moves the library:
//!
//! ```text
//! <data>/key                              the secret local clients read, never shown to the user
//! <data>/libraries/personal/catalogue.db  nodes, versions, journal
//! <data>/libraries/personal/index.db      extracted text; safe to delete, rebuilt from blocks
//! <data>/blocks/ab/cd/<sha256>            file contents in 4 MiB blocks
//! <data>/covers/<digest>.jpg              thumbnails; safe to delete
//! ```

use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;

pub const BLOCK: u64 = 4 << 20;
pub const INBOX: &str = "Inbox";
pub const ROOT: i64 = 1;
/// Larger files are stored and served, but their text is not extracted.
const INDEX_LIMIT: u64 = 32 << 20;
const BODY_LIMIT: usize = 2 << 20;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} was not found")]
    NotFound(String),
    #[error("{path} has a newer version, {head}. Read it, then write again with base {head}.")]
    Conflict { path: String, head: i64 },
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
pub type Result<T> = std::result::Result<T, Error>;

/// Who is making a change. An agent acts as its person but is recorded under its own name.
#[derive(Clone, Debug)]
pub struct Caller {
    pub name: String,
    pub agent: bool,
    pub device: String,
}

#[derive(Clone, Debug, Serialize)]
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
    pub deleted: Option<i64>,
    pub author: Option<String>,
    pub agent: bool,
    pub mime: String,
    /// How a card can show this file: a rendered `image`, the first lines of its `text`, or `none`.
    pub cover: &'static str,
    pub peek: Option<String>,
    /// Folders: how many items are inside, and the first of them, files before folders, for the
    /// card. The web canvas draws a folder's card as its board in miniature, so it takes up to 60;
    /// the Mac app fans the first three.
    pub count: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inside: Vec<Item>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Version {
    pub id: i64,
    pub node: i64,
    pub size: u64,
    pub author: String,
    pub agent: bool,
    pub device: String,
    pub created: i64,
    pub current: bool,
    #[serde(skip)]
    pub blocks: Vec<String>,
    #[serde(skip)]
    pub digest: String,
}

#[derive(Debug, Serialize)]
pub struct JournalRow {
    pub seq: i64,
    pub node: i64,
    pub op: String,
    pub version: Option<i64>,
    pub at: i64,
}

pub struct Commit {
    pub parent: i64,
    pub name: String,
    /// The version this write replaces. A write to an existing file must name its newest version.
    pub base: Option<i64>,
    pub blocks: Vec<String>,
    pub at: Option<(f64, f64)>,
    /// Take a free name instead of adding a version to a file that already has this name.
    pub unique: bool,
    /// Add the version on top of whatever is newest, without naming a base. For a person putting
    /// a file in place by hand; the version it covers stays in the history.
    pub replace: bool,
}

#[derive(Debug, Serialize)]
pub struct Committed {
    pub id: i64,
    pub version: i64,
    pub created: bool,
    /// False when the file already had exactly these contents, so no version was added.
    pub changed: bool,
}

pub struct Library {
    pub data: PathBuf,
    /// The secret local clients read from `<data>/key`.
    pub key: String,
    db: Mutex<Connection>,
    /// Sends the journal number of every change, so open views refresh without polling.
    pub events: broadcast::Sender<i64>,
    slow_index: Mutex<mpsc::Sender<i64>>,
}

const ITEM: &str = "SELECT n.id, n.parent, n.name, n.kind, n.size, n.mtime, n.head, n.x, n.y, n.deleted, \
     v.author, v.agent, v.peek, \
     (SELECT count(*) FROM nodes c WHERE c.parent = n.id AND c.deleted IS NULL) \
     FROM nodes n LEFT JOIN versions v ON v.id = n.head";

fn item(r: &Row) -> rusqlite::Result<Item> {
    let name: String = r.get(2)?;
    let kind: String = r.get(3)?;
    let peek: Option<String> = r.get(12)?;
    let mut mime = if kind == "folder" { "inode/directory".to_string() } else { mime_of(&name) };
    // A file whose extension says nothing, but whose contents read as text, is text.
    if mime == "application/octet-stream" && peek.is_some() {
        mime = "text/plain".into();
    }
    let drawn = (mime.starts_with("image/") && mime != "image/svg+xml") || mime.starts_with("video/") || mime == "application/pdf";
    let cover = if drawn {
        "image"
    } else if peek.is_some() {
        "text"
    } else {
        "none"
    };
    Ok(Item {
        id: r.get(0)?,
        parent: r.get(1)?,
        name,
        kind,
        size: r.get::<_, i64>(4)? as u64,
        mtime: r.get(5)?,
        head: r.get(6)?,
        x: r.get(7)?,
        y: r.get(8)?,
        deleted: r.get(9)?,
        author: r.get(10)?,
        agent: r.get::<_, Option<bool>>(11)?.unwrap_or(false),
        mime,
        cover,
        peek,
        count: r.get(13)?,
        inside: vec![],
        path: None,
        snippet: None,
    })
}

/// Gives each folder in the list the first things inside it, which is what its card is drawn from.
fn inside(db: &Connection, items: &mut [Item]) -> Result<()> {
    let mut first = db.prepare(&format!(
        "{ITEM} WHERE n.parent = ?1 AND n.deleted IS NULL ORDER BY n.kind = 'folder', n.id LIMIT 60"
    ))?;
    for it in items.iter_mut().filter(|it| it.kind == "folder") {
        it.inside = first.query_map([it.id], item)?.collect::<rusqlite::Result<_>>()?;
    }
    Ok(())
}

pub fn mime_of(name: &str) -> String {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        // By extension alone, TypeScript reads as an MPEG transport stream.
        "ts" | "tsx" | "mts" | "cts" => "text/typescript".into(),
        // The guess for these, audio/m4a and audio/m4b, is a type the Mac's players do not play.
        "m4a" | "m4b" => "audio/mp4".into(),
        _ => mime_guess::from_path(name).first_or_octet_stream().essence_str().to_string(),
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn is_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// One name for a file's contents: the block's own sha256 for a one-block file, otherwise the
/// sha256 of the block list.
fn digest_of(blocks: &[String]) -> String {
    match blocks {
        [one] => one.clone(),
        _ => hex::encode(Sha256::digest(blocks.concat().as_bytes())),
    }
}

fn clean_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) || name.len() > 255 {
        return Err(Error::Invalid(format!("{name:?} is not a usable name")));
    }
    Ok(name.to_string())
}

/// Splits `/a/b/c` into its names. `.` and `..` are refused instead of resolved.
pub fn parts(path: &str) -> Result<Vec<String>> {
    path.split('/').filter(|p| !p.trim().is_empty()).map(clean_name).collect()
}

fn journal(db: &Connection, node: i64, op: &str, version: Option<i64>) -> rusqlite::Result<i64> {
    db.execute("INSERT INTO journal(node, op, version, at) VALUES (?1, ?2, ?3, ?4)", params![node, op, version, now()])?;
    Ok(db.last_insert_rowid())
}

fn path_in(db: &Connection, id: i64) -> rusqlite::Result<String> {
    let mut names = vec![];
    let mut at = Some(id);
    while let Some(id) = at.filter(|id| *id != ROOT) {
        let (name, parent): (String, Option<i64>) =
            db.query_row("SELECT name, parent FROM nodes WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        names.push(name);
        at = parent;
    }
    names.reverse();
    Ok(format!("/{}", names.join("/")))
}

fn child(db: &Connection, parent: i64, name: &str) -> rusqlite::Result<Option<Item>> {
    db.query_row(&format!("{ITEM} WHERE n.parent = ?1 AND n.name = ?2 AND n.deleted IS NULL"), params![parent, name], item)
        .optional()
}

fn add_folder(db: &Connection, parent: i64, name: &str, at: Option<(f64, f64)>) -> rusqlite::Result<i64> {
    db.execute(
        "INSERT INTO nodes(parent, name, kind, mtime, x, y) VALUES (?1, ?2, 'folder', ?3, ?4, ?5)",
        params![parent, name, now(), at.map(|p| p.0), at.map(|p| p.1)],
    )?;
    let id = db.last_insert_rowid();
    db.execute("INSERT INTO idx.docs(rowid, name, body) VALUES (?1, ?2, '')", params![id, name])?;
    Ok(id)
}

/// A name no live sibling has: `photo.jpg`, then `photo 2.jpg`, `photo 3.jpg`.
fn free_name(db: &Connection, parent: i64, name: &str) -> rusqlite::Result<String> {
    let (stem, ext) = match name.rfind('.').filter(|i| *i > 0) {
        Some(i) => (&name[..i], &name[i..]),
        None => (name, ""),
    };
    let mut candidate = name.to_string();
    let mut n = 1;
    while child(db, parent, &candidate)?.is_some() {
        n += 1;
        candidate = format!("{stem} {n}{ext}");
    }
    Ok(candidate)
}

impl Library {
    pub fn open(data: &Path) -> Result<Arc<Library>> {
        let home = data.join("libraries/personal");
        for dir in [home.clone(), data.join("blocks"), data.join("covers"), data.join("tmp")] {
            std::fs::create_dir_all(dir)?;
        }
        #[cfg(unix)]
        std::fs::set_permissions(data, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        let db = Connection::open(home.join("catalogue.db"))?;
        db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")?;
        db.execute("ATTACH DATABASE ?1 AS idx", [home.join("index.db").to_string_lossy()])?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS nodes(
                id INTEGER PRIMARY KEY,
                parent INTEGER REFERENCES nodes(id),
                name TEXT NOT NULL,
                kind TEXT NOT NULL CHECK (kind IN ('folder', 'file')),
                head INTEGER,
                size INTEGER NOT NULL DEFAULT 0,
                mtime INTEGER NOT NULL,
                deleted INTEGER,
                x REAL,
                y REAL
            );
            CREATE UNIQUE INDEX IF NOT EXISTS live_names ON nodes(parent, name) WHERE deleted IS NULL;
            CREATE TABLE IF NOT EXISTS versions(
                id INTEGER PRIMARY KEY,
                node INTEGER NOT NULL REFERENCES nodes(id),
                size INTEGER NOT NULL,
                blocks TEXT NOT NULL,
                digest TEXT NOT NULL,
                author TEXT NOT NULL,
                agent INTEGER NOT NULL DEFAULT 0,
                device TEXT NOT NULL,
                created INTEGER NOT NULL,
                peek TEXT
            );
            CREATE INDEX IF NOT EXISTS versions_of ON versions(node);
            CREATE TABLE IF NOT EXISTS journal(
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                node INTEGER NOT NULL,
                op TEXT NOT NULL,
                version INTEGER,
                at INTEGER NOT NULL
            );
            CREATE VIRTUAL TABLE IF NOT EXISTS idx.docs USING fts5(name, body, tokenize = 'unicode61 remove_diacritics 2');
            INSERT OR IGNORE INTO nodes(id, parent, name, kind, mtime) VALUES (1, NULL, '', 'folder', 0);",
        )?;
        if child(&db, ROOT, INBOX)?.is_none() {
            add_folder(&db, ROOT, INBOX, None)?;
        }
        let key = data.join("key");
        if !key.exists() {
            let mut bytes = [0u8; 32];
            std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes))?;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(&key)?.write_all(hex::encode(bytes).as_bytes())?;
        }
        let key = std::fs::read_to_string(key)?.trim().to_string();

        let (slow_index, queue) = mpsc::channel::<i64>();
        let library = Arc::new(Library {
            data: data.to_path_buf(),
            key,
            db: Mutex::new(db),
            events: broadcast::channel(256).0,
            slow_index: Mutex::new(slow_index),
        });
        // PDF text takes long enough to extract that it happens off the write path.
        let weak = Arc::downgrade(&library);
        std::thread::spawn(move || {
            for node in queue {
                let Some(library) = weak.upgrade() else { break };
                library.index(node, true);
            }
        });
        library.rebuild_index_if_missing()?;
        Ok(library)
    }

    fn announce(&self, seq: i64) {
        let _ = self.events.send(seq);
    }

    // Blocks

    pub fn block_path(&self, sha: &str) -> PathBuf {
        self.data.join("blocks").join(&sha[..2]).join(&sha[2..4]).join(sha)
    }

    fn block_len(&self, sha: &str) -> Option<u64> {
        if !is_sha(sha) {
            return None;
        }
        std::fs::metadata(self.block_path(sha)).ok().map(|m| m.len())
    }

    pub fn missing(&self, blocks: &[String]) -> Vec<String> {
        blocks.iter().filter(|sha| self.block_len(sha).is_none()).cloned().collect()
    }

    /// Stores one block after checking that the bytes hash to the name it was sent under.
    pub fn put_block(&self, sha: &str, bytes: &[u8]) -> Result<()> {
        if !is_sha(sha) || bytes.len() as u64 > BLOCK {
            return Err(Error::Invalid("a block is at most 4 MiB and is named by its sha256".into()));
        }
        if hex::encode(Sha256::digest(bytes)) != sha {
            return Err(Error::Invalid(format!("these bytes do not hash to {sha}")));
        }
        let path = self.block_path(sha);
        if path.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(path.parent().unwrap())?;
        let tmp = self.data.join("tmp").join(format!("{sha}.{}", std::process::id()));
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    /// Splits bytes into blocks and stores them. Used for content the relay itself holds, such as
    /// text an agent writes.
    pub fn put_bytes(&self, bytes: &[u8]) -> Result<Vec<String>> {
        bytes
            .chunks(BLOCK as usize)
            .map(|chunk| {
                let sha = hex::encode(Sha256::digest(chunk));
                self.put_block(&sha, chunk).map(|_| sha)
            })
            .collect()
    }

    pub fn read_all(&self, blocks: &[String]) -> Result<Vec<u8>> {
        let mut out = vec![];
        for sha in blocks {
            out.extend(std::fs::read(self.block_path(sha))?);
        }
        Ok(out)
    }

    // Reading the tree

    pub fn get(&self, id: i64) -> Result<Item> {
        let db = self.db.lock().unwrap();
        let mut found = db
            .query_row(&format!("{ITEM} WHERE n.id = ?1"), [id], item)
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("Item {id}")))?;
        found.path = Some(path_in(&db, id)?);
        Ok(found)
    }

    pub fn path_of(&self, id: i64) -> Result<String> {
        Ok(path_in(&self.db.lock().unwrap(), id)?)
    }

    /// Finds the live item at a path. With `or_deleted`, falls back to the most recently deleted
    /// item of that name, which is how a deleted file is named when restoring it.
    pub fn resolve(&self, path: &str, or_deleted: bool) -> Result<Item> {
        let db = self.db.lock().unwrap();
        let names = parts(path)?;
        let mut at = ROOT;
        for (i, name) in names.iter().enumerate() {
            let last = i + 1 == names.len();
            let next = match child(&db, at, name)? {
                Some(found) => Some(found),
                None if last && or_deleted => db
                    .query_row(
                        &format!("{ITEM} WHERE n.parent = ?1 AND n.name = ?2 ORDER BY n.deleted DESC LIMIT 1"),
                        params![at, name],
                        item,
                    )
                    .optional()?,
                None => None,
            };
            at = next.ok_or_else(|| Error::NotFound(path.to_string()))?.id;
        }
        let mut found = db.query_row(&format!("{ITEM} WHERE n.id = ?1"), [at], item)?;
        found.path = Some(path_in(&db, at)?);
        Ok(found)
    }

    pub fn children(&self, folder: i64) -> Result<Vec<Item>> {
        let db = self.db.lock().unwrap();
        let mut list = db.prepare(&format!("{ITEM} WHERE n.parent = ?1 AND n.deleted IS NULL ORDER BY n.id"))?;
        let mut items = list.query_map([folder], item)?.collect::<rusqlite::Result<Vec<_>>>()?;
        inside(&db, &mut items)?;
        Ok(items)
    }

    /// The folders from the top down to this one, for a breadcrumb.
    pub fn crumbs(&self, id: i64) -> Result<Vec<(i64, String)>> {
        let db = self.db.lock().unwrap();
        let mut out = vec![];
        let mut at = Some(id);
        while let Some(id) = at {
            let (name, parent): (String, Option<i64>) =
                db.query_row("SELECT name, parent FROM nodes WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            out.push((id, name));
            at = parent;
        }
        out.reverse();
        Ok(out)
    }

    pub fn history(&self, node: i64) -> Result<Vec<Version>> {
        let db = self.db.lock().unwrap();
        let mut list = db.prepare(
            "SELECT v.id, v.node, v.size, v.author, v.agent, v.device, v.created, v.id = n.head, v.blocks, v.digest \
             FROM versions v JOIN nodes n ON n.id = v.node WHERE v.node = ?1 ORDER BY v.id DESC",
        )?;
        let rows = list.query_map([node], version)?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn version(&self, id: i64) -> Result<Version> {
        let db = self.db.lock().unwrap();
        db.query_row(
            "SELECT v.id, v.node, v.size, v.author, v.agent, v.device, v.created, v.id = n.head, v.blocks, v.digest \
             FROM versions v JOIN nodes n ON n.id = v.node WHERE v.id = ?1",
            [id],
            version,
        )
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("Version {id}")))
    }

    pub fn journal_after(&self, after: i64, limit: i64) -> Result<Vec<JournalRow>> {
        let db = self.db.lock().unwrap();
        let mut list = db.prepare("SELECT seq, node, op, version, at FROM journal WHERE seq > ?1 ORDER BY seq LIMIT ?2")?;
        let rows = list
            .query_map([after, limit], |r| {
                Ok(JournalRow { seq: r.get(0)?, node: r.get(1)?, op: r.get(2)?, version: r.get(3)?, at: r.get(4)? })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn seq(&self) -> Result<i64> {
        Ok(self.db.lock().unwrap().query_row("SELECT coalesce(max(seq), 0) FROM journal", [], |r| r.get(0))?)
    }

    /// Files and bytes in the library, counting each live file's newest version.
    pub fn totals(&self) -> Result<(i64, i64)> {
        Ok(self.db.lock().unwrap().query_row(
            "SELECT count(*), coalesce(sum(size), 0) FROM nodes WHERE kind = 'file' AND deleted IS NULL",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    /// Full-text search over names and extracted text. Every word must match, as a whole word or the start of one.
    pub fn search(&self, query: &str, under: Option<&str>, limit: usize) -> Result<Vec<Item>> {
        let words: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| format!("\"{w}\"*"))
            .collect();
        if words.is_empty() {
            return Ok(vec![]);
        }
        let db = self.db.lock().unwrap();
        let mut find = db.prepare(&format!(
            "{ITEM} JOIN idx.docs d ON d.rowid = n.id WHERE d.docs MATCH ?1 AND n.deleted IS NULL ORDER BY d.rank LIMIT 200"
        ))?;
        let mut snip = db.prepare("SELECT snippet(docs, 1, '**', '**', '…', 14) FROM idx.docs WHERE docs MATCH ?1 AND rowid = ?2")?;
        let fts = words.join(" ");
        let mut out = vec![];
        for found in find.query_map([&fts], item)? {
            let mut found = found?;
            let path = path_in(&db, found.id)?;
            if under.is_some_and(|u| !path.starts_with(&format!("{}/", u.trim_end_matches('/')))) {
                continue;
            }
            let snippet: Option<String> = snip.query_row(params![fts, found.id], |r| r.get(0)).optional()?;
            found.snippet = snippet.filter(|s| s.contains("**")).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "));
            found.path = Some(path);
            out.push(found);
            if out.len() == limit {
                break;
            }
        }
        inside(&db, &mut out)?;
        Ok(out)
    }

    // Changing the tree

    /// The folder a path's last name belongs in, creating the folders on the way.
    pub fn folder_for(&self, path: &str) -> Result<(i64, String)> {
        let mut names = parts(path)?;
        let name = names.pop().ok_or_else(|| Error::Invalid("the path needs a file name".into()))?;
        let mut made = vec![];
        let mut at = ROOT;
        {
            let db = self.db.lock().unwrap();
            for folder in &names {
                at = match child(&db, at, folder)? {
                    Some(found) if found.kind == "folder" => found.id,
                    Some(_) => return Err(Error::Invalid(format!("{folder} is a file, not a folder"))),
                    None => {
                        let id = add_folder(&db, at, folder, None)?;
                        made.push(journal(&db, id, "mkdir", None)?);
                        id
                    }
                };
            }
        }
        made.into_iter().for_each(|seq| self.announce(seq));
        Ok((at, name))
    }

    pub fn mkdir(&self, parent: i64, name: &str, at: Option<(f64, f64)>) -> Result<Item> {
        let name = clean_name(name)?;
        let (id, seq) = {
            let db = self.db.lock().unwrap();
            let name = free_name(&db, parent, &name)?;
            let id = add_folder(&db, parent, &name, at)?;
            (id, journal(&db, id, "mkdir", None)?)
        };
        self.announce(seq);
        self.get(id)
    }

    /// Adds a version. All its blocks must already be stored, so a half-uploaded file never shows.
    pub fn commit(&self, c: Commit, who: &Caller) -> Result<Committed> {
        let name = clean_name(&c.name)?;
        let mut size = 0;
        for (i, sha) in c.blocks.iter().enumerate() {
            let len = self.block_len(sha).ok_or_else(|| Error::Invalid(format!("block {sha} has not been uploaded")))?;
            if i + 1 < c.blocks.len() && len != BLOCK {
                return Err(Error::Invalid("every block but the last is 4 MiB".into()));
            }
            size += len;
        }
        let digest = digest_of(&c.blocks);
        let (done, seq) = {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction()?;
            let folder: Option<String> = tx
                .query_row("SELECT kind FROM nodes WHERE id = ?1 AND deleted IS NULL", [c.parent], |r| r.get(0))
                .optional()?;
            if folder.as_deref() != Some("folder") {
                return Err(Error::NotFound(format!("Folder {}", c.parent)));
            }
            let name = if c.unique { free_name(&tx, c.parent, &name)? } else { name.clone() };
            let (id, created) = match child(&tx, c.parent, &name)? {
                Some(found) if found.kind == "folder" => return Err(Error::Invalid(format!("{name} is a folder"))),
                Some(found) => {
                    let head = found.head.unwrap_or(0);
                    let same: bool = tx.query_row("SELECT digest = ?1 FROM versions WHERE id = ?2", params![digest, head], |r| r.get(0))?;
                    if same {
                        return Ok(Committed { id: found.id, version: head, created: false, changed: false });
                    }
                    if !c.replace && c.base != Some(head) {
                        return Err(Error::Conflict { path: path_in(&tx, found.id)?, head });
                    }
                    (found.id, false)
                }
                None => {
                    tx.execute(
                        "INSERT INTO nodes(parent, name, kind, mtime, x, y) VALUES (?1, ?2, 'file', ?3, ?4, ?5)",
                        params![c.parent, name, now(), c.at.map(|p| p.0), c.at.map(|p| p.1)],
                    )?;
                    (tx.last_insert_rowid(), true)
                }
            };
            tx.execute(
                "INSERT INTO versions(node, size, blocks, digest, author, agent, device, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![id, size as i64, serde_json::to_string(&c.blocks).unwrap(), digest, who.name, who.agent, who.device, now()],
            )?;
            let version = tx.last_insert_rowid();
            tx.execute("UPDATE nodes SET head = ?1, size = ?2, mtime = ?3 WHERE id = ?4", params![version, size as i64, now(), id])?;
            let seq = journal(&tx, id, "write", Some(version))?;
            tx.commit()?;
            (Committed { id, version, created, changed: true }, seq)
        };
        if self.get(done.id).is_ok_and(|it| it.mime == "application/pdf") {
            let _ = self.slow_index.lock().unwrap().send(done.id);
            self.index(done.id, false);
        } else {
            self.index(done.id, true);
        }
        self.announce(seq);
        Ok(done)
    }

    /// Moves, renames or places an item. Each part is optional and they apply together.
    pub fn mv(&self, id: i64, parent: Option<i64>, name: Option<&str>, at: Option<(f64, f64)>) -> Result<Item> {
        if id == ROOT {
            return Err(Error::Invalid("the library itself does not move".into()));
        }
        let seq = {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction()?;
            let it = tx
                .query_row(&format!("{ITEM} WHERE n.id = ?1 AND n.deleted IS NULL"), [id], item)
                .optional()?
                .ok_or_else(|| Error::NotFound(format!("Item {id}")))?;
            let to = parent.unwrap_or(it.parent.unwrap_or(ROOT));
            let name = match name {
                Some(name) => clean_name(name)?,
                None => it.name.clone(),
            };
            let moved = Some(to) != it.parent || name != it.name;
            if moved {
                if it.name == INBOX && it.parent == Some(ROOT) {
                    return Err(Error::Refused("the Inbox stays where it is".into()));
                }
                let target: Option<String> =
                    tx.query_row("SELECT kind FROM nodes WHERE id = ?1 AND deleted IS NULL", [to], |r| r.get(0)).optional()?;
                if target.as_deref() != Some("folder") {
                    return Err(Error::NotFound(format!("Folder {to}")));
                }
                let mut up = Some(to);
                while let Some(folder) = up {
                    if folder == id {
                        return Err(Error::Invalid("a folder cannot move into itself".into()));
                    }
                    up = tx.query_row("SELECT parent FROM nodes WHERE id = ?1", [folder], |r| r.get(0))?;
                }
                if child(&tx, to, &name)?.is_some_and(|other| other.id != id) {
                    return Err(Error::Invalid(format!("{} already has an item named {name}", path_in(&tx, to)?)));
                }
                tx.execute("UPDATE nodes SET parent = ?1, name = ?2, mtime = ?3 WHERE id = ?4", params![to, name, now(), id])?;
                tx.execute("UPDATE idx.docs SET name = ?1 WHERE rowid = ?2", params![name, id])?;
            }
            // A move without a spot clears the old one: it belonged to the folder the item left.
            if at.is_some() || Some(to) != it.parent {
                tx.execute("UPDATE nodes SET x = ?1, y = ?2 WHERE id = ?3", params![at.map(|p| p.0), at.map(|p| p.1), id])?;
            }
            let seq = journal(&tx, id, if moved { "move" } else { "place" }, None)?;
            tx.commit()?;
            seq
        };
        self.announce(seq);
        self.get(id)
    }

    /// Deletes an item and everything in it. Nothing is erased: `restore` brings it back.
    pub fn delete(&self, id: i64) -> Result<()> {
        let it = self.get(id)?;
        if id == ROOT || (it.name == INBOX && it.parent == Some(ROOT)) {
            return Err(Error::Refused(format!("{} cannot be deleted", it.path.unwrap_or_default())));
        }
        let seq = {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction()?;
            let stamp = now();
            tx.execute(
                "WITH RECURSIVE tree(id) AS (SELECT ?1 UNION ALL SELECT n.id FROM nodes n JOIN tree ON n.parent = tree.id WHERE n.deleted IS NULL) \
                 UPDATE nodes SET deleted = ?2 WHERE id IN (SELECT id FROM tree) AND deleted IS NULL",
                params![id, stamp],
            )?;
            tx.execute("DELETE FROM idx.docs WHERE rowid IN (SELECT id FROM nodes WHERE deleted = ?1)", [stamp])?;
            let seq = journal(&tx, id, "delete", None)?;
            tx.commit()?;
            seq
        };
        self.announce(seq);
        Ok(())
    }

    /// Brings back a deleted item, or adds a new version equal to an earlier one.
    pub fn restore(&self, id: i64, to: Option<i64>, who: &Caller) -> Result<Item> {
        let it = self.get(id)?;
        let mut seqs = vec![];
        let mut reindex = vec![];
        {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction()?;
            if let Some(stamp) = it.deleted {
                let home = it.parent.unwrap_or(ROOT);
                let live: bool = tx.query_row("SELECT deleted IS NULL FROM nodes WHERE id = ?1", [home], |r| r.get(0))?;
                if !live {
                    return Err(Error::Invalid(format!("its folder {} is deleted too; restore that first", path_in(&tx, home)?)));
                }
                let name = free_name(&tx, home, &it.name)?;
                let mut tree = tx.prepare(
                    "WITH RECURSIVE tree(id) AS (SELECT ?1 UNION ALL SELECT n.id FROM nodes n JOIN tree ON n.parent = tree.id WHERE n.deleted = ?2) \
                     SELECT id FROM tree",
                )?;
                reindex = tree.query_map(params![id, stamp], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
                drop(tree);
                for node in &reindex {
                    tx.execute("UPDATE nodes SET deleted = NULL WHERE id = ?1", [node])?;
                }
                tx.execute("UPDATE nodes SET name = ?1 WHERE id = ?2", params![name, id])?;
                seqs.push(journal(&tx, id, "restore", None)?);
            }
            if let Some(old) = to.filter(|v| Some(*v) != it.head) {
                let found: Option<(i64, String, String)> = tx
                    .query_row("SELECT size, blocks, digest FROM versions WHERE id = ?1 AND node = ?2", params![old, id], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })
                    .optional()?;
                let (size, blocks, digest) = found.ok_or_else(|| Error::NotFound(format!("Version {old} of this file")))?;
                tx.execute(
                    "INSERT INTO versions(node, size, blocks, digest, author, agent, device, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![id, size, blocks, digest, who.name, who.agent, who.device, now()],
                )?;
                let version = tx.last_insert_rowid();
                tx.execute("UPDATE nodes SET head = ?1, size = ?2, mtime = ?3 WHERE id = ?4", params![version, size, now(), id])?;
                seqs.push(journal(&tx, id, "write", Some(version))?);
                reindex.push(id);
            }
            tx.commit()?;
        }
        for node in reindex {
            self.index(node, true);
        }
        seqs.into_iter().for_each(|seq| self.announce(seq));
        self.get(id)
    }

    /// Saves where items sit on their folder's canvas.
    pub fn place(&self, spots: &[(i64, f64, f64)]) -> Result<()> {
        let mut seq = 0;
        {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction()?;
            for (id, x, y) in spots {
                if tx.execute("UPDATE nodes SET x = ?1, y = ?2 WHERE id = ?3 AND deleted IS NULL", params![x, y, id])? > 0 {
                    seq = journal(&tx, *id, "place", None)?;
                }
            }
            tx.commit()?;
        }
        if seq > 0 {
            self.announce(seq);
        }
        Ok(())
    }

    /// The files that were added or changed last, newest first, each with its path.
    pub fn recent(&self, limit: i64) -> Result<Vec<Item>> {
        let db = self.db.lock().unwrap();
        let mut list = db.prepare(&format!(
            "{ITEM} WHERE n.kind = 'file' AND n.deleted IS NULL ORDER BY n.mtime DESC, n.id DESC LIMIT ?1"
        ))?;
        let mut items = list.query_map([limit], item)?.collect::<rusqlite::Result<Vec<_>>>()?;
        for it in &mut items {
            it.path = Some(path_in(&db, it.id)?);
        }
        Ok(items)
    }

    /// Deleted items whose folder still exists, newest first. Restoring one brings back what was in it.
    pub fn deleted(&self) -> Result<Vec<Item>> {
        let db = self.db.lock().unwrap();
        let mut list = db.prepare(&format!(
            "{ITEM} JOIN nodes p ON p.id = n.parent WHERE n.deleted IS NOT NULL AND p.deleted IS NULL ORDER BY n.deleted DESC, n.id DESC LIMIT 200"
        ))?;
        let mut items = list.query_map([], item)?.collect::<rusqlite::Result<Vec<_>>>()?;
        for it in &mut items {
            it.path = Some(path_in(&db, it.id)?);
        }
        Ok(items)
    }
    // The text index

    /// The text of a version: the file itself when it is UTF-8, or what a PDF says.
    pub fn text(&self, name: &str, v: &Version, pdf: bool) -> Option<String> {
        let mime = mime_of(name);
        let media = ["image/", "video/", "audio/"].iter().any(|kind| mime.starts_with(kind)) && mime != "image/svg+xml";
        if v.size == 0 || v.size > INDEX_LIMIT || media {
            return None;
        }
        let bytes = self.read_all(&v.blocks).ok()?;
        if mime == "application/pdf" {
            if !pdf {
                return None;
            }
            // pdf-extract panics on some files it cannot parse; a bad PDF is still a stored file.
            return std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(&bytes).ok()).ok().flatten();
        }
        if bytes.contains(&0) {
            return None;
        }
        String::from_utf8(bytes).ok()
    }

    /// Puts a live item's name and text into the index. `pdf` is false on the write path, where a
    /// PDF is indexed by name first and its text follows from the background thread.
    fn index(&self, node: i64, pdf: bool) {
        let Ok(it) = self.get(node) else { return };
        let version = it.head.and_then(|head| self.version(head).ok());
        let text = version.as_ref().and_then(|v| self.text(&it.name, v, pdf));
        let is_pdf = it.mime == "application/pdf";
        if is_pdf && pdf && text.is_none() {
            return;
        }
        let mut body = text.clone().unwrap_or_default();
        if body.len() > BODY_LIMIT {
            let mut end = BODY_LIMIT;
            while !body.is_char_boundary(end) {
                end -= 1;
            }
            body.truncate(end);
        }
        let peek = text.filter(|_| !is_pdf).map(|t| t.chars().take(700).collect::<String>());
        let db = self.db.lock().unwrap();
        let live: bool = db.query_row("SELECT deleted IS NULL FROM nodes WHERE id = ?1", [node], |r| r.get(0)).unwrap_or(false);
        let _ = db.execute("DELETE FROM idx.docs WHERE rowid = ?1", [node]);
        if live {
            let _ = db.execute("INSERT INTO idx.docs(rowid, name, body) VALUES (?1, ?2, ?3)", params![node, it.name, body]);
        }
        if let Some(v) = version {
            let _ = db.execute("UPDATE versions SET peek = ?1 WHERE id = ?2", params![peek, v.id]);
        }
        drop(db);
        if is_pdf && pdf {
            self.announce(0);
        }
    }

    /// index.db is derived data. If it was deleted, every live item is indexed again from its blocks.
    fn rebuild_index_if_missing(&self) -> Result<()> {
        let todo: Vec<i64> = {
            let db = self.db.lock().unwrap();
            let indexed: i64 = db.query_row("SELECT count(*) FROM idx.docs", [], |r| r.get(0))?;
            let live: i64 = db.query_row("SELECT count(*) FROM nodes WHERE deleted IS NULL AND id != 1", [], |r| r.get(0))?;
            if indexed >= live {
                return Ok(());
            }
            let mut all = db.prepare("SELECT id FROM nodes WHERE deleted IS NULL AND id != 1")?;
            all.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for node in todo {
            self.index(node, true);
        }
        Ok(())
    }
}

fn version(r: &Row) -> rusqlite::Result<Version> {
    let blocks: String = r.get(8)?;
    Ok(Version {
        id: r.get(0)?,
        node: r.get(1)?,
        size: r.get::<_, i64>(2)? as u64,
        author: r.get(3)?,
        agent: r.get(4)?,
        device: r.get(5)?,
        created: r.get(6)?,
        current: r.get::<_, Option<bool>>(7)?.unwrap_or(false),
        blocks: serde_json::from_str(&blocks).unwrap_or_default(),
        digest: r.get(9)?,
    })
}
