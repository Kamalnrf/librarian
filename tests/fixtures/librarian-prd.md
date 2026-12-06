## TLDR

**Librarian** is a local-first file store that a person and their agents share, meant to replace Drive and Dropbox on hardware the person owns. One Rust binary, `librarian serve`, is the **relay**: it keeps the file tree, every version and who added it in a SQLite file, keeps file contents in a folder or an S3-compatible bucket, and offers one set of operations as an HTTP API, CLI commands and MCP tools. A native **Mac app** carries the relay inside it and is the view of everything in the library: folders, a feed of what agents added, search, previews and history. The same binary takes three **steps**: on one Mac with nothing to sign in to, on the owner's Tailscale network for more devices or a NAS, and at a public address on a small VM for cloud agents such as claude.ai. Agents act as their person, so nobody creates a token, and each library has one setting for what agents may do. This PRD covers the single-player product. People you invite, a web app and phones come later and are listed so the design leaves room for them. Nothing is built or compiled yet. The first three open questions need an answer before step 1 is built.

## User stories

- **S1** As a person whose files live in Drive or Dropbox, I want to keep any file (photos, videos, PDFs, documents) in a library on hardware I own, so I stop paying monthly rent for storage.
- **S2** When I work with an agent on my Mac (Claude Code, Codex, Amp), I want it to find, read and add files in my library without creating a token or signing in, so using it costs no setup.
- **S3** When an agent makes something for me (a report, an image, a dataset), I want it kept in one place with who made it and when, so every artifact can be found later.
- **S4** As the owner, I want one native Mac app that shows everything in the library with search, previews and history, so I have a single view of all I have.
- **S5** When I add a second Mac, I want it to sync a folder with the first over my Tailscale network, so my files are on both without a cloud account.
- **S6** When the relay is unreachable (laptop closed, on a train), I want to keep working on my copy and have it sync later, so the library is never a reason to stop.
- **S7** When I use a cloud agent (claude.ai, ChatGPT), I want to give it my relay's address and approve it once, so it can pull an artifact from anywhere.
- **S8** When a file is changed or deleted by me or by an agent, I want every earlier version kept and restorable, so an agent's mistake costs nothing.
- **S9** When two devices, or a person and an agent, change the same file, I want edits to different lines merged and anything else kept as two versions, so nothing is lost without my seeing it.
- **S10** As someone with an always-on machine at home (a NAS, a mini PC), I want to run the relay there, so my devices sync while my laptop is closed and I still pay no rent.
- **S11** As someone who wants a hosted setup, I want to run the same relay on a small VM with a bucket, so it is always reachable.
- **S12** When I move the relay from my Mac to a NAS or a VM, I want to move it by copying its data, so no history is lost.
- **S13** As an agent, I want the same operations as CLI commands and as MCP tools, with the same names and output, so I can use whichever my host supports.
- **S14** When I add a 20 GB video, I want the upload to resume after an interruption and never show a partial file, so I can trust what is in the library.
- **S15** As the owner, I want to set per library whether agents may edit, only read, or are kept out, so I control agents without managing tokens.
- **S16** Later: as the owner, I want to invite people to a library with a role, so a team can read and add files.

## Goals

- From installing the Mac app to a local agent reading a file from the library takes no account, no token, and one command to register the MCP server.
- Any file type at any size the disk has room for. tv-sync's 50 MB cap per file does not carry over.
- No monthly cost at steps 1 and 2. Step 3 costs what a small VM and a bucket cost.
- A library of 500,000 files stays fast. The catalogue for that many files measured 531 MB, and listing a folder took under a millisecond (see Catalogue under Proposal).
- One binary runs on a Mac, a NAS and a VM, and moving the relay is copying its data folder.
- Every version is kept until its retention ends, and a conflict never overwrites.
- Each device works from its own copy while the relay is unreachable.
- The CLI and the MCP tools cannot drift apart, because each operation is defined once.

### Non-goals

- Inviting people, roles, share links and a web app. They come after step 3 (see Later under Proposal).
- iPhone and Android apps, including camera upload (open question).
- Desktop apps for Windows or Linux. Linux gets the binary only.
- End-to-end encryption in these steps. The relay extracts text and builds the search index, which it cannot do for contents it cannot read (open question).
- A Cloudflare Worker relay. Decided against in favour of a VM.
- Sync between devices with no relay.
- A hosted Librarian service run by us. People run their own relay.
- Editing in the app beyond Markdown. Other files open in their own apps.
- Our own tunnel or TLS. Tailscale, a proxy or the VM platform provide them.
- Tokens that people create and paste for agents.

## Requirements

### Relay (`librarian serve`)

- MUST run as one process that serves the HTTP API and the MCP endpoint, and keep running when the Mac app's window is closed. (S2, S4)
- MUST keep each library's file tree, versions and a numbered journal of changes in one SQLite file, on a disk local to the relay. SQLite's documentation warns that a database on a network share can corrupt. (S8, S12)
- MUST keep file contents named by their sha256, in a folder or an S3-compatible bucket, chosen by a setting that does not depend on where the relay runs. (S1, S10, S11)
- MUST accept any file type and any size the store has room for. (S1, S14)
- MUST move contents in 4 MiB blocks, check each block against its sha256, and resume an interrupted upload or download from the blocks already present. (S14)
- MUST show a new version only after all its blocks are present and checked. (S14)
- MUST record with every version who added it (the person or a named agent), from which device, and when. (S3)
- MUST make every write name the version it was based on, apply writes in one order, and refuse to replace a version the write did not name. (S9)
- MUST keep earlier versions and deleted files until their retention ends, and restore any of them. (S8)
- MUST put a file that an agent adds without naming a folder into an Inbox. (S3)
- MUST extract text from text files and keep a full-text index of contents and file names, rebuilt from the stored files and never synced. (S2, S7)
- MUST listen on localhost only until the owner turns on step 2 or 3. (S2)
- MUST, at step 1, refuse requests from web pages and from other users of the Mac: check `Origin` and `Host`, and require a secret that the CLI and the app read from a file only the user can read. The user never sees or pastes it. (S2)
- MUST produce the same library, with its history, when its data folder is copied to another machine and the binary is started there. (S12)
- SHOULD extract text from PDFs and office documents. (S2, S7)
- SHOULD send events so the app's feed and the devices update without polling. (S4, S5)
- SHOULD offer `librarian backup <destination>`, which copies the catalogue and only the blocks the destination lacks. (S10, S12)
- MAY offer live documents for Markdown that a person and an agent edit at once, and comments on any file, using Loro as tv-sync does. Saving writes an ordinary new version. (S9)

### Operations (CLI and MCP)

- MUST offer `list`, `read`, `search`, `write`, `move`, `delete`, `history` and `restore` as MCP tools and as CLI commands, with the same names, arguments and Markdown output, from one definition per operation. (S13)
- MUST serve MCP over stdio (`librarian mcp`) for agents on the same machine, and over streamable HTTP at `/mcp` on the relay. (S2, S7)
- MUST offer `put` and `get` as CLI commands that move bytes of any size. MCP tools carry text and do not replace them. (S14)
- MUST apply the library's agents setting (edit, read only or kept out) to every MCP call, with no per-agent token. (S2, S15)
- MUST record the agent's name with what it adds. (S3)
- MUST keep tool output small enough for an agent's context: `read` pages long text, and `list` and `search` return a bounded number of rows with a way to ask for more. (S13)
- SHOULD start the relay when `librarian mcp` or a CLI command finds it stopped. (S2)
- SHOULD mark each tool with MCP annotations (`readOnlyHint`, `destructiveHint`) so clients can apply their own prompts. (S15)
- SHOULD return, from `read` on a file that is not text, its details, any extracted text and the `librarian get` command that fetches the bytes. (S13)

### Sync (each device)

- MUST sync a folder on the device with the relay: a local change becomes a write that names its base version, and relay changes arrive by following the journal from the device's last number. (S5, S6)
- MUST keep working from the local copy while the relay is unreachable, and sync when it returns. (S6)
- MUST resolve a write whose base is no longer the newest version this way: merge text files when the two edits touch different lines, and otherwise keep both versions as two files and say so in the feed. (S9)
- MUST NOT delete or replace a local file whose current contents the relay does not have. (S9)
- SHOULD notice a local change within seconds without rescanning the whole folder. (S5)
- SHOULD NOT store a file twice on a Mac that runs both the relay and a synced folder (open question). (S1)
- MAY let a device sync only chosen folders. (S5)

### Mac app

- MUST contain the `librarian` binary, start the relay on localhost at first launch, and keep it running in the background. (S2, S4)
- MUST show folders and files, a feed of what agents and devices added, search, previews through Quick Look, and each file's history with restore. (S3, S4, S8)
- MUST use only the relay's API, so the same app can point at a relay on a NAS or VM with this Mac as one of its devices. (S10, S11)
- MUST accept files by drag and drop and through the synced folder in Finder. (S1)
- SHOULD show each library's agents setting and the relay's devices. (S15)
- SHOULD set up MCP for the local agents it finds, or show the one command that does. (S2)

### Step 2: on your tailnet

- MUST be reachable at the machine's Tailscale name through Tailscale Serve, and take the caller's identity from the `Tailscale-User-Login` header that Serve adds. (S5, S10)
- MUST NOT need an account, password or token of ours at this step. (S5)
- MUST ship Linux builds for x86_64 and arm64 and a container image, so the relay runs on a NAS or any always-on machine. (S10)
- SHOULD move a library from the Mac to another relay with one command. (S12)

### Step 3: at a public address

- MUST serve MCP over HTTPS on port 443 at a public address, because claude.ai and ChatGPT call MCP servers from their vendors' servers. (S7)
- MUST implement MCP authorization in the relay: a 401 that points to protected resource metadata, a `resource` value equal to the exact MCP URL, authorization server metadata, PKCE with S256, Client ID Metadata Documents, and Dynamic Client Registration for older clients. (S7)
- MUST show the owner an Allow screen for each new agent, after the owner signs in with one password or passkey set on the relay. The agent then acts as the owner under each library's agents setting. (S7, S15)
- MUST keep blocks in a bucket and only the catalogue on the VM's disk. (S11)
- SHOULD hand out short-lived signed bucket URLs for block downloads, so file bytes do not pass through the VM. (S11)
- SHOULD copy the catalogue to the bucket on a schedule. (S11, S12)
- SHOULD leave TLS to what sits in front: the VM platform's proxy, Caddy or Tailscale Funnel. (S11)

### Distribution

- MUST ship the Mac app signed and notarized, with the binary inside. (S4)
- MUST publish the `librarian` binary for macOS (universal) and Linux x86_64 and arm64. (S10, S11)
- SHOULD publish a container image and a VM recipe (a `fly.toml` and the bucket settings). (S10, S11)

## Proposal

**Steps.** Each step is a release. A later step adds who can reach the relay and changes nothing about how it stores files.

| Step | What ships | Relay runs on | Reached at | Who the caller is | File contents |
|---|---|---|---|---|---|
| 1. On this Mac | Mac app with the relay inside, CLI, stdio MCP, synced folder | the Mac | localhost | the Mac's user, no sign-in | a folder |
| 2. On your tailnet | other devices, Linux builds, container image | a Mac, NAS or any always-on machine | its Tailscale name | the Tailscale login | a folder |
| 3. At a public address | MCP over HTTPS with built-in authorization, VM recipe | a small VM | public HTTPS on 443 | the owner, who approves each agent once | a bucket |
| Later | people with roles, share links, web app, phones | | | | |

![Librarian architecture](https://ampcode.com/artifacts/visuals/librarian-architecture-c18611b7-0659-4367-9b71-cdfc357cf594)

**Deliverables**

| Deliverable | Contents | How people get it |
|---|---|---|
| Librarian.app | The native Mac app with the `librarian` binary inside | A signed download |
| `librarian` | The relay, the CLI, the stdio MCP server and device sync in one binary | Inside the app, or an archive per OS, or a container image |
| VM recipe | `fly.toml` and bucket settings for step 3 | In the repo |

**Components**

| Piece | What it is | Built on |
|---|---|---|
| Catalogue | One SQLite file per library: tree, versions, journal, file-name index | `rusqlite` with bundled SQLite |
| Block store | File contents as 4 MiB blocks named by sha256, in a folder or a bucket | `object_store` |
| Index | Extracted text and a full-text index. Rebuilt from blocks, never synced | SQLite FTS5 |
| Operations | The eight operations and their Markdown output | ours |
| MCP | The operations as tools over stdio and streamable HTTP | `rmcp` |
| HTTP API | Blocks, commits, journal, events | `axum` |
| Device sync | A folder kept in step with the relay | ours, starting from tv-sync's daemon |
| Live documents | Markdown co-editing and comments | Loro, as in tv-sync |
| Mac app | The view of the library | Swift (assumed, not discussed) |

**Hierarchy.** A relay holds libraries, a library holds folders and files, and a file has versions. A library is the unit that carries the agents setting and, later, its members. Paths read `/<library>/<folder>/<file>`. The owner starts with one personal library, and a write with no path lands in its `Inbox/`.

**Data folder.** Everything the relay owns is in one folder, which is what moves when the relay moves.

```
<data>/
  librarian.toml                 # settings: where blocks go, which steps are on
  libraries/<library-id>/
    catalogue.db                 # SQLite: nodes, versions, journal, names
    index.db                     # extracted text and FTS5. Safe to delete; rebuilt from blocks
    docs/                        # Loro snapshots of live documents
  blocks/ab/cd/<sha256>          # 4 MiB blocks, unless blocks go to a bucket
  uploads/                       # blocks of versions not yet committed
```

**Catalogue.** Four tables hold the tree and its history.

```
nodes(id, parent, name, kind, head, size, mtime)        -- one row per file or folder
versions(id, node, size, blocks, author, device, created) -- blocks is the list of sha256s
journal(seq, node, op, version, at)                     -- what devices follow
names                                                   -- FTS5 over file names
```

A catalogue of this shape, without the `device` column, was measured with synthetic files averaging 1.75 versions each (`catalogue-size.py`, Python's sqlite3 with SQLite 3.46.1 in a Linux sandbox). Extracted text is not included.

| Files | Catalogue size | List a folder | Next 1,000 journal rows | Search names | A file's history |
|---|---|---|---|---|---|
| 100,000 | 107 MB | 0.07 ms | 0.42 ms | 0.02 ms | 0.01 ms |
| 500,000 | 531 MB | 0.05 ms | 0.40 ms | 0.03 ms | 0.01 ms |

**Write path**

1. The client splits the file into 4 MiB blocks and hashes each.
2. It asks the relay which blocks are missing and uploads only those.
3. It commits the path, the base version, the block list and the author.
4. In one SQLite transaction the relay checks that the base is the newest version, adds the version, updates the file's row and appends a journal row with the next number.
5. If the base is not the newest version, the relay refuses and returns the newest one. The client then applies the conflict rule.
6. Devices following the journal fetch the new version, and the indexer extracts its text.

The HTTP API behind this is small. This is a sketch and the interface is not settled.

```
POST /api/blocks/missing              # which of these sha256s do you lack?
PUT  /api/blocks/<sha256>             # one block
GET  /api/blocks/<sha256>
POST /api/libraries/<id>/commit       # path, base, blocks, author
GET  /api/libraries/<id>/journal?after=<seq>
GET  /api/events                      # the feed, as server-sent events
POST /mcp                             # streamable HTTP MCP
```

**Sync.** Each device remembers, per file, the version it last synced. A local change is a commit that names that version as its base. Relay changes arrive from the journal. The conflict rule applies when both sides changed: text files merge when the edits touch different lines, and anything else is kept as two files, with the feed saying which. A test with loro-crdt 1.17.1 showed why the rule stops there: Loro's `text.update` garbled two overlapping edits, while `updateByLine` kept whole lines.

**Operations.** The same eight are MCP tools and CLI commands.

- `list(path="/", page=1)` returns each entry's name, kind, size, time and who added it.
- `read(path, version?, page=1)` returns the text, or the extracted text and details for other files.
- `search(query, path?, limit=10)` returns the path, a snippet, the time and who added it.
- `write(content, path?, base?)` adds a version. With no path it goes to the Inbox. If the file exists and `base` is missing or old, the write is refused with the newest version, so the agent rereads first.
- `move(from, to)` and `delete(path)`. A deleted file stays restorable.
- `history(path)` returns each version's author, device, time and size.
- `restore(path, version)` adds a new version equal to the old one.

```
librarian list | read | search | write | move | delete | history | restore   # the same eight
librarian put <file>... [--to <folder>]      # bytes of any size, resumable
librarian get <path> [--out <file>]
librarian mcp                                # stdio MCP server for local agents
librarian serve | start | stop | status      # the relay
librarian sync <folder>                      # this machine as a device
librarian backup <destination>
librarian devices
librarian login <relay> | logout | whoami    # point this machine at a relay

claude mcp add librarian -- librarian mcp    # registering with Claude Code
```

**Agents and identity.** A person is whoever the step identifies: the Mac's user at step 1, the Tailscale login at step 2, the owner's sign-in at step 3. An agent is a caller that arrives through MCP. It acts as its person, limited by each library's agents setting, and what it adds is recorded under its own name. The setting does not bind an agent that has a shell on the Mac. Such an agent has the user's own access to the synced folder and the CLI (open question).

**Step 3 on a VM.** The VM's disk holds only the catalogue, about 0.5 GB for 500,000 files, and blocks go to a bucket. Fly's smallest machine is $2.19 a month and its volumes cost $0.15 per GB-month. R2 costs $0.015 per GB-month with free egress. A 1 TB library is then $15 a month in R2 and would be $150 a month on the VM's volume. Fly bills traffic by destination, $0.02 per GB to North America and Europe and $0.12 per GB to India, which is why downloads should go straight from the bucket on signed URLs. `object_store` has a `Signer` trait for them.

**Later: people.** People sign in and get a role per library, agents get what their person gets unless the library says otherwise, and a link reaches one file. The tree is already rows that the relay checks on every request, so roles are an addition to the catalogue.

![Librarian sharing example](https://ampcode.com/artifacts/visuals/librarian-sharing-example-83fc68de-5a83-4005-a32d-60c02a6316ee)

**Crates.** `axum` 0.8, `rusqlite` 0.43 (its `bundled` feature compiles SQLite with FTS5, and `backup` copies a live database), `object_store` 0.14 (`fs` and `aws`), `rmcp` 3.11 (`server`, `transport-io`, `transport-streamable-http-server`, `macros`), `loro`, `tokio`, `clap`, `sha2`. Versions and features were read from crates.io in November 2026. The rmcp repo's own example mounts its HTTP service in an `axum` router at `/mcp`.

**Code shape.** One crate and one binary. `catalogue` and `blocks` are the two stores. `ops` holds the eight operations and their Markdown output. `mcp` and `cli` are two thin front ends on `ops`, the way zim-mcp's `mcp.rs` and `cli.rs` both call its `tools.rs`. `api` is the HTTP surface, `sync` is the device side, `index` extracts and searches text, and `auth` holds the step 2 and step 3 identity checks. From tv-sync we plan to reuse the daemon lock, start and stop, atomic file writes, and the Loro room code for live documents.

**Build order for step 1**

1. `librarian serve` with the catalogue and block store, and `put`, `get` and `list` from the CLI.
2. The eight operations as CLI commands and stdio MCP tools from one definition, with search over file names.
3. Versions: `history`, `restore` and deleted files.
4. Folder sync on the same Mac, with the conflict rule.
5. The Mac app: folders, feed, Quick Look, history.
6. Text extraction and search over contents.

**Licensing.** Not decided (open question). tv-sync, whose daemon code we reuse, is GPL-3.

## Rationale and alternatives

The relay is the one place that puts writes in order, and everything else is a client of it or is rebuilt from what it stores. That is why the tree is rows in SQLite, why agents and the app use the same operations, and why moving the relay is copying a folder. We accept that a library syncs only while its relay is on, in exchange for one history that every device and agent agrees on.

**Do nothing: keep Dropbox or Google Drive and use their MCP servers.** Dropbox has a remote MCP server in beta at `mcp.dropbox.com/mcp`, and Google Drive has one in developer preview. Agents can browse and read files through them. The files stay on rented storage (S1), and Dropbox's content tool reads files up to 5 MB.

**Most boring existing option: BearDrive.** It is the closest product, and the overlap is large. From its README and site: one Go binary, `bdrive serve`, storing on S3, GCS, R2, MinIO or a folder. Real files in a synced folder on macOS and Linux. Blobs named by sha256, every version kept and attributed to a person, device and agent. An MCP endpoint at `/mcp` with a consent screen and the tools list, read, glob, grep, write, edit, delete, move, history and restore. Public links and a web UI. AGPL-3.0. It differs from this proposal in four ways we could verify: its view is a web app where S4 asks for a native Mac app, conflicts are last-writer-wins with the loser kept as a conflict file where S9 asks for a merge of separate lines, it has accounts and `bdrive login` where step 1 has none, and it is Go where tv-sync is Rust. We have not tested it with large photos and videos or measured its disk use. Whether to build on it is the second open question.

**Sync between devices with no relay, the way Syncthing works.** It needs no always-on machine. But nothing puts writes in one order or records which agent wrote a version, and a cloud agent has no single address to call (S3, S7). We know this from Syncthing's design and have not tested it.

**The tree as one Loro doc, as tv-sync does it.** Every device would hold the whole doc in memory. Measured with loro-crdt 1.17.1 in Node: 37 MB at 20,000 files, 139 MB at 100,000 and 588 MB at 500,000. Roles also cannot be enforced inside a doc that every member holds in full.

**A Cloudflare Worker relay, as tv-sync has.** Each library would be one Durable Object, capped at 10 GB of SQLite and 2 MB per row, with request bodies capped at 100 MB on Free and Pro zones. Text extraction needs native libraries, which we expect not to fit in a Worker. It would also be a second host to maintain beside the native binary. Decided: a small VM.

**One TypeScript Worker everywhere, run locally in `workerd`.** tv-sync's relay does this for development. Every Mac and NAS would ship `workerd`, and files would sit in a simulated R2 where a plain folder would do.

**Two relays behind one HTTP API.** tv-sync has this shape, but its relay is about 500 lines. Librarian's relay holds the tree, versions, search and sign-in, so each feature would be written twice.

**Cloudflare Containers.** The disk is wiped when the container sleeps, so a SQLite file cannot live there.

**Whole files as single blobs with a size cap, as tv-sync does.** tv-sync stores each file as one blob and skips files over 50 MB (`MAX_FILE` in `src/files.rs`). Videos need blocks and resume (S14).

**File contents on the VM's volume.** A Fly volume costs ten times what R2 does per GB and bills for the size provisioned.

**The catalogue on a NAS share while the relay runs on another machine.** SQLite's documentation warns that locking and sync on network filesystems have corrupted databases. File blocks can live on a share; the catalogue cannot.

**Tokens for agents.** Creating and pasting a token for each agent is friction the owner asked to remove. Agents act as their person, and one setting per library limits them.

**MCP only, or CLI only.** MCP tool calls carry text, so large files need `put` and `get`. Cloud agents have no shell, so they need MCP. Each covers what the other cannot.

**Separate code for the CLI and the MCP tools.** The two would drift. zim-mcp shows one module serving both.

**Merging every text conflict automatically.** The Loro test above garbled overlapping edits. Merging only edits to different lines and keeping both versions otherwise never invents text.

**Extracting text on the device that uploads.** Considered for the Worker relay, which could not extract. With a native relay, extraction stays on the relay, so the index is rebuilt from stored files and is never synced.

**An existing OAuth server library.** `oxide-auth` was last released in June 2024, and the MCP SDK's two authorization examples hand-write the server in `axum` (514 and 726 lines). We write the same for step 3.

**Tailscale Funnel or Cloudflare Tunnel as the public address.** Funnel is in beta, is limited to ports 443, 8443 and 10000, has bandwidth limits and passes no identity headers. Cloudflare Tunnel's terms restrict video and large files on its Free, Pro and Business plans. Either is fine for trying step 3 from a Mac, and a VM is the always-on answer.

**TLS inside the binary.** `rustls-acme` would do it, but certificates would become ours to keep working. Every step already has something in front that does TLS.

**A web app before the Mac app.** A web app needs sign-in, which step 1 avoids, and the owner asked for a native app as the view of everything.

## Prior art

- Snow Crash's Librarian, the name.
- tv-sync, the Loro sync daemon and relay this grows from: https://github.com/Kamalnrf/tv-sync
- zim-mcp, for one set of operations behind a CLI and MCP, and for this PRD's format: https://github.com/gordonbrander/zim-mcp
- BearDrive, a synced folder for agents with history and MCP: https://beardrive.ai and https://github.com/runbear-io/beardrive
- Dropbox's remote MCP server: https://help.dropbox.com/integrations/connect-dropbox-mcp-server
- Google Drive's MCP server: https://developers.google.com/workspace/drive/api/guides/configure-mcp-server
- Syncthing, Seafile and Nextcloud, self-hosted file sync: https://syncthing.net, https://www.seafile.com/en/home/, https://nextcloud.com
- Loro: https://loro.dev
- `rmcp`, the official Rust MCP SDK, and its server examples: https://github.com/modelcontextprotocol/rust-sdk/tree/main/examples/servers
- MCP authorization: https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization
- OAuth protected resource metadata, RFC 9728: https://www.rfc-editor.org/rfc/rfc9728
- `object_store`: https://github.com/apache/arrow-rs-object-store
- SQLite over a network, and FTS5: https://www.sqlite.org/useovernet.html, https://www.sqlite.org/fts5.html
- Tailscale Serve and Funnel: https://tailscale.com/kb/1312/serve, https://tailscale.com/kb/1223/funnel
- Durable Objects limits: https://developers.cloudflare.com/durable-objects/platform/limits/
- Fly and R2 pricing: https://fly.io/docs/about/pricing/, https://developers.cloudflare.com/r2/pricing/
- Containers on a NAS: https://www.synology.com/en-us/dsm/packages/ContainerManager, https://www.qnap.com/en/software/container-station

## Open questions

The first three change what step 1 builds.

- **Should a Mac that runs the relay hold each file twice?** As proposed, the block store and the synced folder both hold the newest version, so a 200 GB library takes 400 GB on the relay Mac. Other devices hold it once. Options: accept it; keep whole files in the folder store and clone them into the synced folder with APFS `clonefile`, which Apple documents as using no extra space on the same volume, with 4 MiB blocks kept as the unit of transfer and of bucket storage; or have no synced folder on the relay Mac. Recommended: the clone, after a one-day test on a Mac. Default: run that test before the store's layout is fixed.
- **Build the relay, or use BearDrive's?** If BearDrive handles a real photo and video library, the work could shrink to the Mac app on top of its hub. Recommended: an hour's test with a 20 GB video and a few thousand photos before step 1. Default: build the relay as proposed.
- **Does the Mac app replace Television, or show its channels?** Asked earlier and not answered. Default: Librarian is its own app and tv-sync stays as it is.
- **What does kept out mean for an agent with a shell?** It can read the synced folder and run the CLI as the user. Options: document the limit; keep such a library out of the synced folder and have the CLI ask the app for approval; or encrypt it on disk. Default: document the limit at step 1.
- **How does the relay learn an agent's name?** The name the MCP client reports about itself, or a flag or environment variable for the CLI. Neither is checked against a client yet.
- **How does a cloud agent get a file that is not text?** `read` can return extracted text, and it could return a short-lived link or an MCP image block. Not designed.
- **How long are old versions kept?** Default: until the owner prunes them, with the app showing how much space they take.
- **End-to-end encryption.** The owner called it good to have. It conflicts with search on the relay. One option is encrypted libraries that are searched only on devices. Default: not in steps 1 to 3.
- **Phones.** Is camera upload needed, and how soon? Asked earlier and not answered.
- **Restricted folders inside a shared library.** Needed for teams, or is a second library enough? Asked earlier and not answered.
- **Which extractors for PDFs and office documents,** and does extraction fit in a 256 MB VM? Not measured.
- **How is a block checked when it is uploaded straight to the bucket?** The relay does not see the bytes. Not worked out.
- **Does one arguments struct per operation feed both `clap` and the MCP schema?** Planned and not compiled.
- **Does watching for local changes hold at 500,000 files on macOS?** tv-sync rescans every 2 seconds, which will not. Not tested.
- **Can the `Tailscale-User-Login` header be trusted when the relay runs in a container on a NAS?** It must come only from the local Tailscale daemon. Not tested.
- **ChatGPT.** Full MCP is on its Business, Enterprise and Edu plans only, and Pro is read-only, so S7 is partly out of reach there.
- **A password or a passkey for the owner at step 3?** Default: a passkey, with a password as the fallback.
- **License.** Default: GPL-3.0, the same as tv-sync.
- **Mac app technology.** Swift and SwiftUI are assumed and were not discussed.
