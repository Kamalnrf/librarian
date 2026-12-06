//! Librarian: a file store on your own machine that you and your agents share.
//!
//! The relay, its HTTP client and the eight operations live here, so the `librarian` command and
//! the desktop app run the same code.

pub mod api;
pub mod client;
pub mod covers;
pub mod library;
pub mod mcp;
pub mod ops;

use std::{path::Path, sync::Arc};

/// Opens the library in `data`, ready to be served on `port`.
pub fn relay(data: &Path, port: u16, trust_host: Option<String>, owner: Option<String>) -> Result<api::App, String> {
    let lib = library::Library::open(data).map_err(|e| format!("Could not open the library in {}: {e}", data.display()))?;
    let owner = owner.or_else(|| std::env::var("USER").or_else(|_| std::env::var("USERNAME")).ok()).unwrap_or_else(|| "You".into());
    let cfg = api::Config { port, trust_host: trust_host.map(|host| host.to_ascii_lowercase()), owner };
    Ok(api::App { lib, cfg: Arc::new(cfg) })
}

/// Serves a library on 127.0.0.1 until the process ends. Blocks the calling thread.
pub fn serve(app: api::App) -> Result<(), String> {
    let port = app.cfg.port;
    tokio::runtime::Runtime::new()
        .map_err(|e| e.to_string())?
        .block_on(api::serve(app))
        .map_err(|e| format!("The relay could not listen on port {port}: {e}"))
}
