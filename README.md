# Librarian

**A file library you and your agents share, on a machine you own.**

Put any file in. Every version is kept, along with who added it. Your agents get the same access you have, and they don't need a token.

![The Librarian canvas: folders, photos, a boarding pass, notes and a video as cards](docs/screenshots/canvas.jpg)

```
   you                         your agents
 ┌───────────┐   ┌────────────────────────────────────────┐
 │  the app  │   │  Claude, Amp, scripts …                │
 │  browser  │   │  librarian CLI · MCP (stdio or HTTP)   │
 └─────┬─────┘   └───────────────────┬────────────────────┘
       │                             │
       └──────────────┬──────────────┘
                      ▼
          ┌────────────────────────┐
          │  relay                 │   librarian serve
          │  127.0.0.1:7777        │   HTTP API · web page · MCP
          └───────────┬────────────┘
                      ▼
          ┌────────────────────────┐
          │  ~/.librarian          │   SQLite: tree, versions, who
          │                        │   blocks: the bytes, 4 MiB each
          └────────────────────────┘
```

## What it does

- **Any file, any size.** Uploads are split into blocks, so a file that's already there isn't sent again and an interrupted upload picks up where it stopped.
- **Nothing is lost.** Every save makes a new version. A delete can be undone, and `restore` brings back any earlier version.
- **Agents are first-class.** An agent works through the same eight operations you do. What it adds is recorded under its name and marked with a blue dot in the app.
- **A canvas, not a file list.** Files are cards you place wherever you like. Folders unfold where they are, and files open into a viewer for images, PDFs, Markdown, code, tables, video and audio.

| Folders unfold in place | Files open with their history |
| --- | --- |
| ![The Sunken Library folder unfolded on the canvas](docs/screenshots/folder.jpg) | ![A Markdown file Claude edited, with both versions listed](docs/screenshots/view-md.jpg) |
| **⌘K searches names and text** | **Dark mode** |
| ![Searching "dragon" finds a line inside session notes](docs/screenshots/search.jpg) | ![The canvas in dark mode](docs/screenshots/dark.jpg) |

## Install

On a Mac or Linux, one command installs the app and the `librarian` command, and connects Claude Code and Amp if you have them:

```sh
curl -fsSL https://raw.githubusercontent.com/kamalnrf/librarian/main/install.sh | sh
```

Run it again to update. The app also looks for a new release once a day and offers it in its top corner. On Windows, or to pick a file yourself, use the downloads below.

| | |
| --- | --- |
| **Mac app**, Apple silicon | [Librarian-macos-arm64.dmg](https://github.com/kamalnrf/librarian/releases/latest/download/Librarian-macos-arm64.dmg) |
| **Mac app**, Intel | [Librarian-macos-x64.dmg](https://github.com/kamalnrf/librarian/releases/latest/download/Librarian-macos-x64.dmg) |
| **Linux app**, x64 | [AppImage](https://github.com/kamalnrf/librarian/releases/latest/download/Librarian-linux-x64.AppImage) · [.deb](https://github.com/kamalnrf/librarian/releases/latest/download/Librarian-linux-x64.deb) |
| **Linux app**, arm64 | [AppImage](https://github.com/kamalnrf/librarian/releases/latest/download/Librarian-linux-arm64.AppImage) · [.deb](https://github.com/kamalnrf/librarian/releases/latest/download/Librarian-linux-arm64.deb) |
| **Windows app**, x64 | [Installer](https://github.com/kamalnrf/librarian/releases/latest/download/Librarian-windows-x64-setup.exe) · [portable .zip](https://github.com/kamalnrf/librarian/releases/latest/download/Librarian-windows-x64-portable.zip) |
| **Relay and CLI** only | [Linux x64](https://github.com/kamalnrf/librarian/releases/latest/download/librarian-linux-x64.tar.gz) · [Linux arm64](https://github.com/kamalnrf/librarian/releases/latest/download/librarian-linux-arm64.tar.gz) · [macOS arm64](https://github.com/kamalnrf/librarian/releases/latest/download/librarian-macos-arm64.tar.gz) · [macOS x64](https://github.com/kamalnrf/librarian/releases/latest/download/librarian-macos-x64.tar.gz) · [Windows x64](https://github.com/kamalnrf/librarian/releases/latest/download/librarian-windows-x64.zip) |

Open the DMG and drag Librarian to Applications. The app starts its own relay, and the `librarian` command is inside it at `Librarian.app/Contents/MacOS/librarian`. Until the app is notarized, macOS blocks it the first time it opens: go to **System Settings → Privacy & Security** and click **Open Anyway**.

On Linux, make the AppImage executable and run it (`chmod +x Librarian-linux-x64.AppImage`), or install the .deb (`sudo apt install ./Librarian-linux-x64.deb`), which also adds the `librarian` command. The app needs Vulkan, which current desktop distributions have. Videos and songs open in your system's player instead of in the app, on Linux and Windows.

On Windows, run the installer. It needs no administrator rights, adds Librarian to the Start menu, and puts `librarian` on your PATH. Until the installer is signed, SmartScreen warns the first time: click **More info → Run anyway**.

On a server, unpack the tarball and run `./librarian serve`. It listens on http://127.0.0.1:7777 and keeps its data in `~/.librarian`.

All releases are on the [releases page](https://github.com/kamalnrf/librarian/releases).

## Connect an agent

The installer already connects Claude Code and Amp. For another agent, or after installing by hand, run:

```sh
claude mcp add librarian -- librarian mcp
```

Then just ask it something like *"save this as a note in my library"* or *"find the sourdough recipe."*

## How an agent's change looks

```
 kamal     ──put──▶  session-12.md   v16   424 B
 Claude    ──write─▶  session-12.md   v19   553 B   ← current, blue dot
                         │
                         └─ librarian restore … --version 16   brings back kamal's
```

A write has to name the version it replaces. If someone else saved in the meantime, the write is refused with the newer version number, so changes never silently overwrite each other.

---

<details>
<summary><b>Command reference</b></summary>

Every command talks to the relay at `--url` (default `http://127.0.0.1:7777`). Add `--agent <name>` to record changes under an agent's name.

| Command | What it does |
| --- | --- |
| `librarian list [folder]` | List a folder, 50 entries per page (`--page`) |
| `librarian read <path>` | Print a file's text in pages, or its details if it isn't text (`--version`, `--page`) |
| `librarian search <words>` | Search names and text; every word must match (`--path <folder>`, `--limit`) |
| `librarian write <text> [--path p] [--base v]` | Save text. `-` reads from stdin. With no path, it goes to `/Inbox`, named after its first line |
| `librarian put <files…> [--to folder]` | Add files or whole folders of any size |
| `librarian get <path> [--out file] [--version v]` | Download a file's bytes (`--out -` for stdout) |
| `librarian move <from> <to>` | Move or rename. A `to` ending in `/` keeps the name |
| `librarian delete <path>` | Delete a file or folder. Nothing is erased |
| `librarian history <path>` | List versions, with who saved each one and from which device |
| `librarian restore <path> [--version v]` | Undelete, or make an earlier version current |
| `librarian status` | Is the relay running, and what does it hold |
| `librarian open` | Print a URL that opens the library in a browser |
| `librarian serve [--port] [--owner] [--trust-host]` | Run the relay |
| `librarian mcp` | Serve the operations to an agent over stdio |

```console
$ printf '# Shopping\n\n- flour\n- more flour\n' | librarian --agent Amp write -
Saved /Inbox/shopping.md as version 20, its first.

$ librarian search dragon
- /The Sunken Library/session-12.md (text/markdown, 553 B, added by Claude (agent))
  > …the **dragon** in the Lighthouse Stacks is not hostile, just very, very shushy.

$ librarian delete /haiku.txt
Deleted /haiku.txt. Nothing is erased: restore '/haiku.txt' brings it back.
```

</details>

<details>
<summary><b>Connecting agents</b></summary>

- **Stdio MCP** (recommended): `librarian mcp`. It reads the relay's key from the data folder, so there's no token to paste. The app's **Librarian → Connect an Agent…** shows the exact command, pointing at the `librarian` binary inside the app.
- **HTTP MCP**: `http://127.0.0.1:7777/mcp`, sent with `Authorization: Bearer <contents of ~/.librarian/key>`.
- **Any shell**: the CLI above, with `--agent <name>` or `LIBRARIAN_AGENT`.

The MCP tools are `list`, `read`, `search`, `write`, `move`, `delete`, `history` and `restore`. Each agent is recorded under the name its MCP client reports.

</details>

<details>
<summary><b>Where your data lives</b></summary>

The whole library is one folder, so copying the folder moves the library.

```
~/.librarian/
├── key                              secret local clients read (mode 600)
├── libraries/personal/catalogue.db  tree, versions, journal
├── libraries/personal/index.db      extracted text; rebuilt if deleted
├── blocks/ab/cd/<sha256>            file contents, 4 MiB blocks
└── covers/<digest>.jpg              thumbnails; rebuilt if deleted
```

Settings: `LIBRARIAN_DATA` (folder), `LIBRARIAN_URL` (relay address for the CLI) and `LIBRARIAN_PORT` (the app's relay port, default 7777).

</details>

<details>
<summary><b>Security</b></summary>

The relay listens on `127.0.0.1` only. Each request needs the key from the data folder. Other host names and cross-site origins are refused. To reach it from elsewhere, put it behind a proxy that has already signed you in and pass `--trust-host <name>`.

</details>

<details>
<summary><b>Build and test</b></summary>

```sh
cargo build                          # relay and CLI, any platform
sh app/bundle.sh [--dev]             # Mac app → target/Librarian.app (macOS only)
sh app/linux/bundle.sh               # Linux app → target/dist/*.AppImage, *.deb
git tag v0.1.0 && git push --tags    # CI builds and publishes a release (.github/workflows/release.yml)

cargo test -p librarian-canvas       # canvas rules: layout, springs, text
cargo build && tests/relay-check.sh  # a real relay on an empty library, end to end (needs curl, jq)
```

```
src/      relay, HTTP API, CLI, MCP           (crate: librarian)
canvas/   canvas rules with no window          (crate: librarian-canvas)
app/      the app for Mac, Linux, Windows; GPUI (crate: librarian-app)
web/      the browser page the relay serves
```

`librarian-canvas` is tested against `web/index.html`, so the web page and the app lay a library out the same way.

</details>
