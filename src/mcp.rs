//! The eight operations as MCP tools.
//!
//! The same tools are served two ways: over streamable HTTP by the relay itself, and over stdio by
//! `librarian mcp`, which passes each call on to the relay. An agent is recorded under the name its
//! client gives when it connects.

use std::sync::Arc;

use rmcp::{
    RoleServer, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    service::RequestContext,
    tool, tool_handler, tool_router,
};

use crate::{
    client::Client,
    library::{Caller, Library},
    ops::{self, DeleteArgs, HistoryArgs, ListArgs, MoveArgs, Op, ReadArgs, RestoreArgs, SearchArgs, WriteArgs},
};

#[derive(Clone)]
pub enum Backend {
    /// Inside the relay.
    Library(Arc<Library>),
    /// In `librarian mcp`, which talks to a relay.
    Relay(Client),
}

#[derive(Clone)]
pub struct Tools {
    backend: Backend,
    tool_router: ToolRouter<Self>,
}

impl Tools {
    pub fn new(backend: Backend) -> Self {
        Self { backend, tool_router: Self::tool_router() }
    }

    async fn run(&self, op: Op, context: RequestContext<RoleServer>) -> Result<String, String> {
        let name = context.client_info().map(|client| client.title.unwrap_or(client.name)).filter(|name| !name.trim().is_empty());
        let name = name.unwrap_or_else(|| "An agent".into());
        let backend = self.backend.clone();
        let done = tokio::task::spawn_blocking(move || match backend {
            Backend::Library(library) => {
                ops::run(&library, op, &Caller { name, agent: true, device: "mcp".into() }).map_err(|e| e.to_string())
            }
            Backend::Relay(mut client) => {
                client.agent = Some(name);
                client.op(&op)
            }
        });
        done.await.unwrap_or_else(|e| Err(format!("Librarian hit a bug running this: {e}")))
    }
}

#[tool_router]
impl Tools {
    #[tool(
        description = "Lists the files and folders in one folder of the user's Librarian library. Use it to see what exists before you read or write. Returns a table of each entry's name, kind, size, time changed and who added it, 50 entries per page. To find a file by words in its name or text, use search instead.",
        annotations(title = "List a folder", read_only_hint = true)
    )]
    async fn list(&self, Parameters(args): Parameters<ListArgs>, context: RequestContext<RoleServer>) -> Result<String, String> {
        self.run(Op::List(args), context).await
    }

    #[tool(
        description = "Returns the text of one file, with the version number that write needs as base. A PDF returns its extracted text. A file with no text, such as a photo or a video, returns its details and the shell command that fetches its bytes. Long text comes in pages.",
        annotations(title = "Read a file", read_only_hint = true)
    )]
    async fn read(&self, Parameters(args): Parameters<ReadArgs>, context: RequestContext<RoleServer>) -> Result<String, String> {
        self.run(Op::Read(args), context).await
    }

    #[tool(
        description = "Finds files and folders whose name or text contains every word of the query, as a whole word or the start of one. Returns each path with a matching excerpt, best match first. Use read on a path to see the whole file.",
        annotations(title = "Search the library", read_only_hint = true)
    )]
    async fn search(&self, Parameters(args): Parameters<SearchArgs>, context: RequestContext<RoleServer>) -> Result<String, String> {
        self.run(Op::Search(args), context).await
    }

    #[tool(
        description = "Saves text as a file in the library, where the user sees it at once. Omit path to put it in the Inbox, the place for anything you add without being told where. To change a file that exists, read it first and pass the version number read reported as base. The write is refused when someone saved a newer version in between, and the refusal names that version. Earlier versions stay in the file's history. Text only: for an image, a PDF or any other binary file, run `librarian put <file>` in a shell.",
        annotations(title = "Write a file", read_only_hint = false, destructive_hint = false)
    )]
    async fn write(&self, Parameters(args): Parameters<WriteArgs>, context: RequestContext<RoleServer>) -> Result<String, String> {
        self.run(Op::Write(args), context).await
    }

    #[tool(
        name = "move",
        description = "Moves or renames a file or folder. Folders missing from the new path are created. Refused when the new path is already taken.",
        annotations(title = "Move or rename", read_only_hint = false, destructive_hint = false)
    )]
    async fn move_item(&self, Parameters(args): Parameters<MoveArgs>, context: RequestContext<RoleServer>) -> Result<String, String> {
        self.run(Op::Move(args), context).await
    }

    #[tool(
        description = "Deletes a file, or a folder with everything in it. Nothing is erased: restore with the same path brings it back.",
        annotations(title = "Delete", read_only_hint = false, destructive_hint = true)
    )]
    async fn delete(&self, Parameters(args): Parameters<DeleteArgs>, context: RequestContext<RoleServer>) -> Result<String, String> {
        self.run(Op::Delete(args), context).await
    }

    #[tool(
        description = "Lists a file's versions, newest first, with who saved each one, from which device and when. Pass a version number to read to see that version, or to restore to make it current again.",
        annotations(title = "Show a file's history", read_only_hint = true)
    )]
    async fn history(&self, Parameters(args): Parameters<HistoryArgs>, context: RequestContext<RoleServer>) -> Result<String, String> {
        self.run(Op::History(args), context).await
    }

    #[tool(
        description = "Brings back a deleted file or folder, or makes an earlier version of a file current again by saving it as a new version.",
        annotations(title = "Restore", read_only_hint = false, destructive_hint = false)
    )]
    async fn restore(&self, Parameters(args): Parameters<RestoreArgs>, context: RequestContext<RoleServer>) -> Result<String, String> {
        self.run(Op::Restore(args), context).await
    }
}

#[tool_handler(
    router = self.tool_router,
    name = "librarian",
    instructions = "Librarian is the user's own file store, shared between them, their devices and their agents. Paths start at the top of the library, such as /Projects/plan.md. What you add is recorded under your name and shows up in the user's library right away. You may do whatever the user may."
)]
impl ServerHandler for Tools {}
