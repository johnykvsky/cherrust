# cherrust

A fast, plain text, hierarchical note taking app for Linux, written in Rust with GTK 4.

[![CI](https://github.com/johnykvsky/cherrust/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/johnykvsky/cherrust/actions/workflows/ci.yml)
[![Version](https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fjohnykvsky%2Fcherrust%2Fmain%2FCargo.toml&query=%24.package.version&label=version&color=brightgreen)](CHANGELOG.md)
![Rust](https://img.shields.io/badge/Rust-1.92%2B-orange?logo=rust)
![GUI](https://img.shields.io/badge/GUI-GTK%204-blue?logo=gtk)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Inspired by [CherryTree](https://github.com/giuspen/cherrytree), but deliberately much smaller:
notes are **plain text, markdown or JSON**. There is no rich text, images, tables or syntax
highlighting. cherrust is an independent project, not affiliated with CherryTree.
See [how the two differ](COMPARISON.md).

---

![Screenshot](cherrust.jpg)

## Features
- Tree of notes with drag and drop, a trash, tags, read only notes and right click menu
- Search in one note or in all of them (names, tags and texts), with regular expressions;
  all matches in the open note are highlighted
- Undo for moving notes around the tree
- Jump to a note by name (Ctrl+T)
- Lists and to-dos that continue on Enter
- Export a note, a subtree or the whole document to `.txt`, `.md` and `.json` files
- Light and dark themes (or follow the system), settings and shortcuts in JSON
- One SQLite file per document, optional autosave, crash recovery and automatic backups

## Benchmark: cherrust and CherryTree

| | cherrust, 10 notes | CherryTree, 10 notes | cherrust, 5 000 notes | CherryTree, 5 000 notes |
|---|---|---|---|---|
| Window appears | **282 ms** | 348 ms | **274 ms** | 1180 ms |
| CPU time, first 5 s | **350 ms** | 520 ms | **360 ms** | 1370 ms |
| Memory (PSS) | **35 MB** | 41 MB | **32 MB** | 47 MB |
| Memory (RSS) | **81 MB** | 109 MB | **76 MB** | 116 MB |
| Processes | **1** | 4 | **1** | 4 |
| Threads | **10** | 16 | **11** | 16 |

The 5 000 note document is 60 MB.

**How it was measured** (December 2026): cherrust 0.0.1 release build and CherryTree 1.7.2 from
the distribution, on Manjaro Linux (Cinnamon, X11), AMD Ryzen 7 5800H. Medians of 10 alternating
runs, with the same generated plain text content in `.crb` and `.ctb`, and a fresh temporary
configuration. Memory and threads were read 5 seconds after start.

**Read it with care:** these are warm starts; "window appears" can be slightly before the content
is fully drawn; only startup and idle were compared, not typing, scrolling or searching; and
CherryTree does far more than cherrust, so part of its cost pays for features left out here.

cherrust's own storage and search on the same 60 MB document (`make bench`): loading the tree
5 ms, saving one changed note 0.3 ms, searching all notes about 65 ms.

## Build and install

Needs Rust 1.92 or newer, GTK 4.12+, GtkSourceView 5 and SQLite. Developed and tested on
Manjaro only; the package names for other distributions are a guide.

```sh
# Arch / Manjaro
sudo pacman -S --needed rust gtk4 gtksourceview5 sqlite base-devel
# Debian / Ubuntu (use rustup if the packaged Rust is too old)
sudo apt install build-essential libgtk-4-dev libgtksourceview-5-dev libsqlite3-dev
# Fedora
sudo dnf install rust cargo gcc make gtk4-devel gtksourceview5-devel sqlite-devel
```

```sh
make build                  # optimised build
make run FILE=notes.crb     # created if it does not exist
make check                  # clippy and tests
make install                # to ~/.local: app, icon, menu entry, .crb file type
make                        # list all targets
```

## Using it
- Save with the Save button or Ctrl+S. With `"autosave": true` (off by default) changes are also
  written about a second after you pause.
- If the file cannot be saved (it was moved or deleted, is read only, or another program changed
  it), you are offered Save As, and when closing also Discard. The status bar shows the reason.
- Rename a note with F2 or right click → Rename / Properties.
- Find in all notes: Ctrl+Shift+F.
- Take back a move with Ctrl+Z while the tree has focus, or Tree → Undo Move.
- With autosave off, unsaved changes are noted in `notes.crb.recovery` within a few seconds.
  If the app stops before you save, it offers to restore them the next time. If the document has
  changed since, they are kept in `notes.crb.recovery-old`, and File → Import Recovered Notes adds
  their texts as new notes.
- Enter continues `- `, `1. ` and `- [ ] ` lists in text and markdown notes. Enter on an empty
  item ends the list, Shift+Enter is a plain newline.
- Esc closes the app, saving first (or asking, with autosave off). If the find bar, a menu or a
  dialog is open, Esc closes that instead.
- With `"minimize_to_tray": true`, Esc hides the window and the app keeps running. Click the tray
  icon to bring it back. Unsaved changes stay unsaved, unless autosave is on. The close button and
  Ctrl+Q still quit. Without a system tray (GNOME needs the AppIndicator extension), Esc closes the
  app as usual.
- Before the first write after opening, the previous version is copied to `notes.crb~`.
- Deleted notes stay in the trash until it is emptied. That erases their text from the file at the
  next save; backups still have it.

## Settings
| Path | Content |
|------|---------|
| `~/.config/cherrust/settings.json` | theme, fonts, editing options, autosave, backups, shortcuts |
| `~/.config/cherrust/themes/*.json` | `light` and `dark` |
| `~/.local/state/cherrust/` | window size, recent documents, expanded notes |

| Setting | Values (default first) |
|---------|------------------------|
| `theme` | `"dark"`, `"light"`, `"auto"` (follow the system) or the name of your own theme |
| `tree_icons` | `"stars"`, `"type"`, `"none"` |
| `autosave` | `false`, `true` |
| `watch_file` | `false`, `true`: reload when another program changes the file |
| `continue_lists` | `true`, `false` |
| `close_on_escape` | `true`, `false` |
| `minimize_to_tray` | `false`, `true`: show a tray icon, and let Esc hide the window there |

Edits to the file apply at the next start, or when you toggle a view option.

## Coming from CherryTree
cherrust does not open CherryTree files. A separate script converts SQLite documents (`.ctb`);
it needs only Python 3 and reads the original without changing it:

```sh
tools/ctb2crb.py notes.ctb        # writes notes.crb
```

Formatting is dropped, code boxes and tables become markdown, and **images and attached files
are not carried over**. XML (`.ctd`) and password protected documents are not supported.

## Storage format
An SQLite file with `application_id` 0x43524231 and `user_version` 1. Table `node` holds the
tree and properties, table `body` the texts. See `src/core/doc.rs`.

## License
[MIT](LICENSE)
