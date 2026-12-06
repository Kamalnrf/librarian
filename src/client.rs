//! How the command line and the stdio MCP server reach a relay.
//!
//! Both read the relay's secret from its data folder, so nobody is asked for a token.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{library::BLOCK, ops::Op};

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone)]
pub struct Client {
    pub base: String,
    key: String,
    /// When set, changes are recorded under this agent's name instead of the person's.
    pub agent: Option<String>,
    device: String,
    http: ureq::Agent,
}

/// Percent-encodes a value for a query string.
pub fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Every file under `root`, with the path it gets in the library relative to the folder it is
/// added to. A single file is its own only entry.
pub fn walk(root: &Path, relative: String, out: &mut Vec<(PathBuf, String)>) -> std::io::Result<()> {
    if !root.is_dir() {
        out.push((root.to_path_buf(), relative));
        return Ok(());
    }
    let mut entries = std::fs::read_dir(root)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != ".DS_Store" {
            walk(&entry.path(), format!("{relative}/{name}"), out)?;
        }
    }
    Ok(())
}

impl Client {
    pub fn new(base: &str, data: &Path, agent: Option<String>) -> Result<Client> {
        let key = std::fs::read_to_string(data.join("key")).map_err(|_| {
            format!("No relay has run with the data folder {}. Start one with: librarian serve", data.display())
        })?;
        let device = std::fs::read_to_string("/etc/hostname")
            .ok()
            .or_else(|| std::env::var("HOSTNAME").ok())
            // macOS has no /etc/hostname and does not export HOSTNAME.
            .or_else(|| std::process::Command::new("hostname").output().ok().and_then(|out| String::from_utf8(out.stdout).ok()))
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| "this machine".into());
        let http = ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).build());
        Ok(Client { base: base.trim_end_matches('/').to_string(), key: key.trim().to_string(), agent, device, http })
    }

    /// The address that signs a browser on this machine in to the relay's own page.
    pub fn open_url(&self) -> String {
        format!("{}/open?key={}", self.base, self.key)
    }

    /// The header that signs a request in, for a program that asks the relay itself, such as a
    /// player that streams a file.
    pub fn authorization(&self) -> String {
        format!("Bearer {}", self.key)
    }

    fn down(&self, e: ureq::Error) -> String {
        format!("The relay at {} is not answering ({e}). Start it with: librarian serve", self.base)
    }

    fn headers<B>(&self, request: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
        let request = request.header("Authorization", self.authorization()).header("X-Librarian-Device", encode(&self.device));
        match &self.agent {
            Some(name) => request.header("X-Librarian-Agent", encode(name)),
            None => request,
        }
    }

    /// Reads a JSON reply, turning the relay's `{"error": …}` into the error it describes.
    fn reply(&self, mut response: ureq::http::Response<ureq::Body>) -> Result<Value> {
        let status = response.status();
        let text = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(value);
        }
        Err(value["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("The relay answered {status}: {text}")))
    }

    pub fn get(&self, path: &str) -> Result<Value> {
        let response = self.headers(self.http.get(format!("{}{path}", self.base))).call().map_err(|e| self.down(e))?;
        self.reply(response)
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let response = self.headers(self.http.post(format!("{}{path}", self.base))).send_json(body).map_err(|e| self.down(e))?;
        self.reply(response)
    }

    /// Runs one of the eight operations on the relay and returns its Markdown.
    pub fn op(&self, op: &Op) -> Result<String> {
        let reply = self.post("/api/op", &serde_json::to_value(op).map_err(|e| e.to_string())?)?;
        Ok(reply["text"].as_str().unwrap_or_default().to_string())
    }

    /// Uploads a file of any size and commits it at `path`, whose folders are created.
    pub fn put(&self, file: &Path, path: &str) -> Result<Value> {
        self.put_at(file, json!({ "path": path }))
    }

    /// Uploads a file of any size and commits it where `target` says: a `path`, or a `parent`
    /// folder and a `name`, with an optional `x` and `y` on that folder's canvas. Blocks the relay
    /// already has are not sent again, which is also what lets an interrupted upload continue.
    pub fn put_at(&self, file: &Path, mut target: Value) -> Result<Value> {
        let open = || std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()));
        let mut blocks = vec![];
        each_block(&mut open()?, |chunk| {
            blocks.push(hex::encode(Sha256::digest(chunk)));
            Ok(())
        })?;
        let missing = self.post("/api/blocks/missing", &json!({ "blocks": blocks }))?;
        let missing: Vec<&str> = missing["missing"].as_array().map(|list| list.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let mut n = 0;
        let mut sent = 0;
        each_block(&mut open()?, |chunk| {
            let sha = &blocks[n];
            n += 1;
            if !missing.contains(&sha.as_str()) {
                return Ok(());
            }
            sent += 1;
            let response = self
                .headers(self.http.put(format!("{}/api/blocks/{sha}", self.base)))
                .header("Content-Type", "application/octet-stream")
                .send(chunk)
                .map_err(|e| self.down(e))?;
            self.reply(response).map(|_| ())
        })?;
        target["blocks"] = json!(blocks);
        target["replace"] = json!(true);
        let mut done = self.post("/api/commit", &target)?;
        done["sent"] = json!(sent);
        done["blocks"] = json!(blocks.len());
        Ok(done)
    }

    /// A small reply's bytes, such as a cover.
    pub fn bytes(&self, path: &str) -> Result<Vec<u8>> {
        let mut response = self.headers(self.http.get(format!("{}{path}", self.base))).call().map_err(|e| self.down(e))?;
        if !response.status().is_success() {
            return self.reply(response).map(|_| vec![]);
        }
        response.body_mut().read_to_vec().map_err(|e| e.to_string())
    }

    /// The first `limit` bytes of a file, which is all of a file that is no longer than that.
    pub fn start_of(&self, id: i64, version: Option<i64>, limit: u64) -> Result<Vec<u8>> {
        let version = version.map(|v| format!("?version={v}")).unwrap_or_default();
        let request = self.headers(self.http.get(format!("{}/api/file/{id}{version}", self.base))).header("Range", format!("bytes=0-{}", limit.saturating_sub(1)));
        let mut response = request.call().map_err(|e| self.down(e))?;
        if !response.status().is_success() {
            return self.reply(response).map(|_| vec![]);
        }
        // A relay that does not cut the reply is cut here.
        let mut bytes = vec![];
        response.body_mut().as_reader().take(limit).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        Ok(bytes)
    }

    /// The relay's stream of changes. It sends a `data:` line with a journal number after each
    /// change, and stays open until the relay stops.
    pub fn events(&self) -> Result<impl Read + use<>> {
        let response = self.headers(self.http.get(format!("{}/api/events", self.base))).call().map_err(|e| self.down(e))?;
        if !response.status().is_success() {
            return Err(self.reply(response).err().unwrap_or_else(|| "The relay refused the change stream.".into()));
        }
        Ok(response.into_body().into_reader())
    }

    /// Streams a file's bytes into `out`.
    pub fn download(&self, id: i64, version: Option<i64>, out: &mut dyn Write) -> Result<u64> {
        let version = version.map(|v| format!("?version={v}")).unwrap_or_default();
        let response = self.headers(self.http.get(format!("{}/api/file/{id}{version}", self.base))).call().map_err(|e| self.down(e))?;
        if !response.status().is_success() {
            return self.reply(response).map(|_| 0);
        }
        std::io::copy(&mut response.into_body().into_reader(), out).map_err(|e| e.to_string())
    }
}

/// Reads a file in 4 MiB blocks. The last block is whatever remains.
fn each_block(file: &mut std::fs::File, mut f: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let mut buffer = vec![0u8; BLOCK as usize];
    loop {
        let mut filled = 0;
        while filled < buffer.len() {
            match file.read(&mut buffer[filled..]).map_err(|e| e.to_string())? {
                0 => break,
                n => filled += n,
            }
        }
        if filled == 0 {
            return Ok(());
        }
        f(&buffer[..filled])?;
        if filled < buffer.len() {
            return Ok(());
        }
    }
}
