//! The relay's HTTP surface: the browser view, the API it and the command line use, and MCP.
//!
//! Who may call. The relay listens on localhost only. A request must carry the relay's secret,
//! which local clients read from the data folder, unless it arrives through the one host named by
//! `--trust-host`: a proxy in front of the relay that has already signed its owner in, such as
//! Tailscale Serve. Requests from other web pages are refused by their `Origin`, and requests for
//! any other host name by their `Host`.

use std::{convert::Infallible, path::PathBuf, sync::Arc};

use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{
        Html, IntoResponse, Redirect, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post, put},
};
use futures_util::{Stream, StreamExt, stream};
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::{
    client::encode,
    covers,
    library::{BLOCK, Caller, Commit, Error, INBOX, Library, ROOT, Result},
    mcp::{Backend, Tools},
    ops::{self, Op},
};

pub struct Config {
    pub port: u16,
    /// A host name whose requests come through a proxy that has signed the owner in.
    pub trust_host: Option<String>,
    /// The name changes made by the person are recorded under.
    pub owner: String,
}

#[derive(Clone)]
pub struct App {
    pub lib: Arc<Library>,
    pub cfg: Arc<Config>,
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Error::NotFound(_) => StatusCode::NOT_FOUND,
            Error::Conflict { .. } => StatusCode::CONFLICT,
            Error::Invalid(_) => StatusCode::BAD_REQUEST,
            Error::Refused(_) => StatusCode::FORBIDDEN,
            Error::Db(_) | Error::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        let head = match &self {
            Error::Conflict { head, .. } => Some(*head),
            _ => None,
        };
        (status, Json(json!({ "error": self.to_string(), "head": head }))).into_response()
    }
}

fn refuse(status: StatusCode, why: &str) -> Response {
    (status, Json(json!({ "error": why }))).into_response()
}

/// Compares two secrets without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |diff, (x, y)| diff | (x ^ y)) == 0
}

fn has_key(headers: &HeaderMap, key: &str) -> bool {
    let text = |name| headers.get(name).and_then(|v: &HeaderValue| v.to_str().ok());
    let bearer = text(header::AUTHORIZATION).and_then(|v| v.strip_prefix("Bearer "));
    let cookie = text(header::COOKIE).and_then(|v| v.split(';').find_map(|c| c.trim().strip_prefix("librarian=")));
    bearer.or(cookie).is_some_and(|given| same(given, key))
}

async fn guard(State(app): State<App>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let port = app.cfg.port;
    let trusted = app.cfg.trust_host.as_deref() == Some(host.as_str());
    let local = [format!("localhost:{port}"), format!("127.0.0.1:{port}"), format!("[::1]:{port}")].contains(&host);
    if !trusted && !local {
        return refuse(StatusCode::FORBIDDEN, "This relay does not answer to that host name.");
    }
    if let Some(origin) = headers.get(header::ORIGIN) {
        let origin = origin.to_str().unwrap_or("");
        if origin != format!("http://{host}") && origin != format!("https://{host}") {
            return refuse(StatusCode::FORBIDDEN, "This relay does not take requests from other web pages.");
        }
    }
    // The page and the sign-in link hold no library data.
    let open = matches!(request.uri().path(), "/" | "/open");
    if !open && !trusted && !has_key(headers, &app.lib.key) {
        return refuse(StatusCode::UNAUTHORIZED, "Open this library with the address that `librarian open` prints.");
    }
    next.run(request).await
}

fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (other, _) => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Who is calling: the library's owner, or an agent that gave its name. An agent holds the same key
/// and may do what its owner may; its name only records who made each version.
fn caller(app: &App, headers: &HeaderMap) -> Caller {
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(decode).filter(|v| !v.trim().is_empty());
    let device = text("x-librarian-device").unwrap_or_else(|| "browser".into());
    match text("x-librarian-agent") {
        Some(name) => Caller { name, agent: true, device },
        None => Caller { name: app.cfg.owner.clone(), agent: false, device },
    }
}

/// Runs catalogue and file work off the async threads.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|e| Err(Error::Invalid(format!("the relay hit a bug: {e}"))))
}

async fn page() -> impl IntoResponse {
    ([(header::CACHE_CONTROL, "no-store")], Html(include_str!("../web/index.html")))
}

#[derive(Deserialize)]
struct OpenQuery {
    key: String,
}

/// Signs this browser in. `librarian open` prints the link, so the key is never typed.
async fn open(State(app): State<App>, Query(q): Query<OpenQuery>) -> Response {
    if !same(&q.key, &app.lib.key) {
        return refuse(StatusCode::FORBIDDEN, "That link is not for this relay.");
    }
    let cookie = format!("librarian={}; HttpOnly; SameSite=Strict; Path=/; Max-Age=31536000", app.lib.key);
    ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
}

async fn status(State(app): State<App>) -> Result<Json<Value>> {
    blocking(move || {
        let (files, bytes) = app.lib.totals()?;
        Ok(Json(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "files": files,
            "bytes": bytes,
            "seq": app.lib.seq()?,
            "owner": app.cfg.owner,
            "data": app.lib.data,
        })))
    })
    .await
}

async fn folder(State(app): State<App>, Path(id): Path<i64>) -> Result<Json<Value>> {
    blocking(move || {
        let lib = &app.lib;
        let it = lib.get(id)?;
        if it.kind != "folder" || it.deleted.is_some() {
            return Err(Error::NotFound(format!("Folder {id}")));
        }
        let mut items = lib.children(id)?;
        // At the top, the Inbox is shown as its own strip instead of as one more folder.
        let mut inbox = Value::Null;
        if id == ROOT {
            if let Some(at) = items.iter().position(|it| it.name == INBOX && it.kind == "folder") {
                let found = items.remove(at);
                inbox = json!({ "id": found.id, "items": lib.children(found.id)? });
            }
        }
        let (files, bytes) = lib.totals()?;
        Ok(Json(json!({
            "folder": it,
            "crumbs": lib.crumbs(id)?,
            "items": items,
            "inbox": inbox,
            "seq": lib.seq()?,
            "files": files,
            "bytes": bytes,
        })))
    })
    .await
}

#[derive(Deserialize)]
struct PathQuery {
    path: String,
}

async fn resolve(State(app): State<App>, Query(q): Query<PathQuery>) -> Result<Json<Value>> {
    blocking(move || Ok(Json(json!(app.lib.resolve(&q.path, false)?)))).await
}

async fn history(State(app): State<App>, Path(id): Path<i64>) -> Result<Json<Value>> {
    blocking(move || Ok(Json(json!(app.lib.history(id)?)))).await
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
}

async fn search(State(app): State<App>, Query(q): Query<SearchQuery>) -> Result<Json<Value>> {
    blocking(move || Ok(Json(json!(app.lib.search(&q.q, None, 60)?)))).await
}

/// The few files added or changed last. The page offers them before anything is typed.
async fn recent(State(app): State<App>) -> Result<Json<Value>> {
    blocking(move || Ok(Json(json!(app.lib.recent(5)?)))).await
}

async fn deleted(State(app): State<App>) -> Result<Json<Value>> {
    blocking(move || Ok(Json(json!(app.lib.deleted()?)))).await
}

#[derive(Deserialize)]
struct JournalQuery {
    #[serde(default)]
    after: i64,
}

/// What changed after a journal number, oldest first. A device follows this to stay in step.
async fn journal(State(app): State<App>, Query(q): Query<JournalQuery>) -> Result<Json<Value>> {
    blocking(move || Ok(Json(json!(app.lib.journal_after(q.after, 1000)?)))).await
}

#[derive(Deserialize)]
struct Blocks {
    blocks: Vec<String>,
}

async fn missing(State(app): State<App>, Json(r): Json<Blocks>) -> Result<Json<Value>> {
    blocking(move || Ok(Json(json!({ "missing": app.lib.missing(&r.blocks) })))).await
}

async fn put_block(State(app): State<App>, Path(sha): Path<String>, body: Bytes) -> Result<Json<Value>> {
    blocking(move || {
        app.lib.put_block(&sha, &body)?;
        Ok(Json(json!({ "stored": sha })))
    })
    .await
}

#[derive(Deserialize)]
struct CommitRequest {
    /// Either a whole path, whose folders are created, or a parent folder and a name.
    path: Option<String>,
    parent: Option<i64>,
    name: Option<String>,
    base: Option<i64>,
    blocks: Vec<String>,
    x: Option<f64>,
    y: Option<f64>,
    #[serde(default)]
    replace: bool,
}

async fn commit(State(app): State<App>, headers: HeaderMap, Json(r): Json<CommitRequest>) -> Result<Json<Value>> {
    let who = caller(&app, &headers);
    blocking(move || {
        let lib = &app.lib;
        let (parent, name) = match (r.path, r.parent, r.name) {
            (Some(path), _, _) => lib.folder_for(&path)?,
            (None, Some(parent), Some(name)) => (parent, name),
            _ => return Err(Error::Invalid("a commit names a path, or a parent folder and a name".into())),
        };
        let commit = Commit { parent, name, base: r.base, blocks: r.blocks, at: r.x.zip(r.y), unique: false, replace: r.replace };
        let done = lib.commit(commit, &who)?;
        let size = lib.get(done.id)?.size;
        Ok(Json(json!({
            "id": done.id,
            "version": done.version,
            "created": done.created,
            "changed": done.changed,
            "path": lib.path_of(done.id)?,
            "size": size,
        })))
    })
    .await
}

#[derive(Deserialize)]
struct MkdirRequest {
    parent: i64,
    name: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    /// Items to move into the new folder, which is how dropping one file on another makes a folder.
    #[serde(default)]
    children: Vec<i64>,
}

async fn mkdir(State(app): State<App>, Json(r): Json<MkdirRequest>) -> Result<Json<Value>> {
    blocking(move || {
        let lib = &app.lib;
        let made = lib.mkdir(r.parent, r.name.as_deref().unwrap_or("New folder"), r.x.zip(r.y))?;
        for child in r.children {
            lib.mv(child, Some(made.id), None, None)?;
        }
        Ok(Json(json!(lib.get(made.id)?)))
    })
    .await
}

#[derive(Deserialize)]
struct MoveRequest {
    id: i64,
    parent: Option<i64>,
    name: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
}

async fn mv(State(app): State<App>, Json(r): Json<MoveRequest>) -> Result<Json<Value>> {
    blocking(move || Ok(Json(json!(app.lib.mv(r.id, r.parent, r.name.as_deref(), r.x.zip(r.y))?)))).await
}

#[derive(Deserialize)]
struct PlaceRequest {
    spots: Vec<(i64, f64, f64)>,
}

async fn place(State(app): State<App>, Json(r): Json<PlaceRequest>) -> Result<Json<Value>> {
    blocking(move || {
        app.lib.place(&r.spots)?;
        Ok(Json(json!({ "placed": r.spots.len() })))
    })
    .await
}

#[derive(Deserialize)]
struct ItemRequest {
    id: i64,
    version: Option<i64>,
}

async fn delete(State(app): State<App>, Json(r): Json<ItemRequest>) -> Result<Json<Value>> {
    blocking(move || {
        app.lib.delete(r.id)?;
        Ok(Json(json!({ "deleted": r.id })))
    })
    .await
}

async fn restore(State(app): State<App>, headers: HeaderMap, Json(r): Json<ItemRequest>) -> Result<Json<Value>> {
    let who = caller(&app, &headers);
    blocking(move || Ok(Json(json!(app.lib.restore(r.id, r.version, &who)?)))).await
}

/// One of the eight operations, for the command line and the stdio MCP server.
async fn op(State(app): State<App>, headers: HeaderMap, Json(op): Json<Op>) -> Result<Json<Value>> {
    let who = caller(&app, &headers);
    blocking(move || Ok(Json(json!({ "text": ops::run(&app.lib, op, &who)? })))).await
}

/// Tells an open view that the library changed, by sending the journal's newest number.
async fn events(State(app): State<App>) -> Result<Sse<impl Stream<Item = std::result::Result<Event, Infallible>>>> {
    let changes = stream::unfold(app.lib.events.subscribe(), |mut rx| async move {
        match rx.recv().await {
            Ok(seq) => Some((Ok(Event::default().data(seq.to_string())), rx)),
            // The view missed some numbers; any event makes it look again.
            Err(RecvError::Lagged(_)) => Some((Ok(Event::default().data("0")), rx)),
            Err(RecvError::Closed) => None,
        }
    });
    // A first line right away, so a proxy in front passes the stream on instead of waiting for one.
    let hello = stream::once(async { Ok(Event::default().comment("connected")) });
    Ok(Sse::new(hello.chain(changes)).keep_alive(KeepAlive::default()))
}

async fn cover(State(app): State<App>, Path(id): Path<i64>) -> Result<Response> {
    let bytes = blocking(move || covers::cover(&app.lib, id)).await?;
    // The view asks for a cover by the version it shows, so a stored answer never goes stale.
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "private, max-age=31536000, immutable")], bytes).into_response())
}

/// The size of every page of a PDF, so the view can lay the pages out before drawing any.
async fn pages(State(app): State<App>, Path(id): Path<i64>) -> Result<Json<Value>> {
    blocking(move || Ok(Json(json!({ "pages": covers::pages(&app.lib, id)? })))).await
}

/// One page of a PDF, counted from 0, drawn to be read.
async fn page_image(State(app): State<App>, Path((id, n)): Path<(i64, usize)>) -> Result<Response> {
    let bytes = blocking(move || covers::page(&app.lib, id, n)).await?;
    // Asked for by version, like a cover.
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "private, max-age=31536000, immutable")], bytes).into_response())
}

#[derive(Deserialize)]
struct FileQuery {
    version: Option<i64>,
    download: Option<String>,
}

/// The first and last byte a `Range` header asks for, when it asks for one satisfiable range.
fn range(headers: &HeaderMap, size: u64) -> Option<(u64, u64)> {
    let spec = headers.get(header::RANGE)?.to_str().ok()?.strip_prefix("bytes=")?;
    let (from, to) = spec.split_once('-')?;
    if size == 0 {
        return None;
    }
    let (start, end) = if from.is_empty() {
        (size.saturating_sub(to.parse().ok()?), size - 1)
    } else {
        (from.parse().ok()?, to.parse().unwrap_or(size - 1).min(size - 1))
    };
    (start <= end).then_some((start, end))
}

/// A file's bytes, read block by block. Ranges work, which is what lets a browser seek in a video.
async fn file(State(app): State<App>, headers: HeaderMap, Path(id): Path<i64>, Query(q): Query<FileQuery>) -> Result<Response> {
    let lib = app.lib.clone();
    let (it, v) = blocking(move || {
        let it = lib.get(id)?;
        let v = lib.version(q.version.or(it.head).ok_or_else(|| Error::NotFound(format!("The contents of {}", it.name)))?)?;
        if v.node != it.id {
            return Err(Error::NotFound(format!("Version {} of {}", v.id, it.name)));
        }
        Ok((it, v))
    })
    .await?;

    let size = v.size;
    let asked = range(&headers, size);
    let (start, end) = asked.unwrap_or((0, size.saturating_sub(1)));
    let length = if size == 0 { 0 } else { end - start + 1 };
    let body = if size == 0 {
        Body::empty()
    } else {
        let wanted: Vec<(u64, PathBuf)> =
            (start / BLOCK..=end / BLOCK).filter_map(|i| Some((i, app.lib.block_path(v.blocks.get(i as usize)?)))).collect();
        Body::from_stream(stream::iter(wanted).then(move |(i, path)| async move {
            let bytes = Bytes::from(tokio::fs::read(path).await?);
            let first = i * BLOCK;
            let to = ((end + 1 - first) as usize).min(bytes.len());
            let from = (start.saturating_sub(first) as usize).min(to);
            Ok::<_, std::io::Error>(bytes.slice(from..to))
        }))
    };

    // Only kinds a browser shows without running anything from the file are served to be shown.
    // Text of any kind is served as plain text, and everything else as a download.
    let mime = it.mime.as_str();
    let shown = ["image/", "video/", "audio/"].iter().any(|kind| mime.starts_with(kind)) || mime == "application/pdf";
    let text = mime.starts_with("text/") || it.peek.is_some();
    let content_type = if shown {
        mime
    } else if text {
        "text/plain; charset=utf-8"
    } else {
        "application/octet-stream"
    };
    let disposition = if q.download.is_some() || !(shown || text) { "attachment" } else { "inline" };

    let mut response = Response::new(body);
    *response.status_mut() = if asked.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK };
    let h = response.headers_mut();
    let value = |text: &str| HeaderValue::from_str(text).unwrap_or(HeaderValue::from_static("application/octet-stream"));
    h.insert(header::CONTENT_TYPE, value(content_type));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CONTENT_DISPOSITION, value(&format!("{disposition}; filename*=UTF-8''{}", encode(&it.name))));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    if asked.is_some() {
        h.insert(header::CONTENT_RANGE, value(&format!("bytes {start}-{end}/{size}")));
    }
    // A stored file never gets to act as a page of the relay. Browsers refuse to show a PDF under
    // this header, and their PDF viewers isolate it themselves.
    if mime != "application/pdf" {
        h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox"));
    }
    Ok(response)
}

pub fn router(app: App) -> Router {
    let mut hosts = vec!["localhost".to_string(), "127.0.0.1".into(), "::1".into()];
    hosts.extend(app.cfg.trust_host.clone());
    let lib = app.lib.clone();
    let mcp: StreamableHttpService<Tools, LocalSessionManager> = StreamableHttpService::new(
        move || Ok(Tools::new(Backend::Library(lib.clone()))),
        Default::default(),
        StreamableHttpServerConfig::default().with_allowed_hosts(hosts),
    );
    Router::new()
        .route("/", get(page))
        .route("/open", get(open))
        .route("/api/status", get(status))
        .route("/api/folder/{id}", get(folder))
        .route("/api/resolve", get(resolve))
        .route("/api/history/{id}", get(history))
        .route("/api/search", get(search))
        .route("/api/recent", get(recent))
        .route("/api/deleted", get(deleted))
        .route("/api/journal", get(journal))
        .route("/api/file/{id}", get(file))
        .route("/api/cover/{id}", get(cover))
        .route("/api/pages/{id}", get(pages))
        .route("/api/page/{id}/{n}", get(page_image))
        .route("/api/events", get(events))
        .route("/api/blocks/missing", post(missing))
        .route("/api/blocks/{sha}", put(put_block))
        .route("/api/commit", post(commit))
        .route("/api/mkdir", post(mkdir))
        .route("/api/move", post(mv))
        .route("/api/place", post(place))
        .route("/api/delete", post(delete))
        .route("/api/restore", post(restore))
        .route("/api/op", post(op))
        .nest_service("/mcp", mcp)
        // A block is 4 MiB, and text an agent writes arrives in one request.
        .layer(DefaultBodyLimit::max(BLOCK as usize + (1 << 20)))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

pub async fn serve(app: App) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", app.cfg.port)).await?;
    axum::serve(listener, router(app)).await
}
