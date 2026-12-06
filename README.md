# Librarian

A file library that you and your agents share, on hardware you own. It is meant to replace Drive and Dropbox: any file goes in, every version is kept with who added it, and an agent reaches it with the same access you have.

- **The relay**, `librarian serve`, keeps the file tree and every version in SQLite and the contents in a folder. It serves an HTTP API, a web page, and MCP over HTTP.
- **The CLI**, `librarian`, has the same operations for agents and the terminal (`list`, `read`, `search`, `write`, `put`, `get`, `move`, `delete`, `history`, `restore`), and `librarian mcp` serves them over stdio.
- **The Mac app** runs the relay inside it and shows the library as a canvas: files are cards that you place anywhere, a folder unfolds where it is, and a file opens out of its card into a viewer for images, PDFs, Markdown, code, tables, video and audio.

## Build

```sh
cargo build                 # the relay and CLI, on any platform
sh app/bundle.sh            # the Mac app, as target/Librarian.app (macOS only)
```

`librarian-canvas` holds the canvas rules with no window (layout, springs, text), so they are tested on any machine. Its tests check them against the web page in `web/index.html`, so the page and the Mac app lay a library out the same way.

## Test

```sh
cargo test -p librarian-canvas
cargo build && tests/relay-check.sh    # runs a relay on an empty library and checks it end to end
```
