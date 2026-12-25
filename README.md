# cherrust

A fast, plain text, hierarchical note taking app for Linux, written in Rust with
[egui](https://github.com/emilk/egui).

[![CI](https://github.com/johnykvsky/cherrust/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/johnykvsky/cherrust/actions/workflows/ci.yml)
[![Version](https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fjohnykvsky%2Fcherrust%2Fmain%2FCargo.toml&query=%24.package.version&label=version&color=brightgreen)](CHANGELOG.md)
![Rust](https://img.shields.io/badge/Rust-1.95%2B-orange?logo=rust)
![GUI](https://img.shields.io/badge/GUI-egui-blue)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Inspired by [CherryTree](https://github.com/giuspen/cherrytree), but deliberately much smaller:
notes are **plain text, markdown or JSON**. There is no rich text, images, tables or syntax
highlighting. cherrust is an independent project, not affiliated with CherryTree.
See [how the two differ](COMPARISON.md).

---

![Screenshot](cherrust.png)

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

**These numbers are from cherrust 0.0.1, which used GTK 4.** They were not measured again since
the move to egui. For what that changed, see [below](#gtk-and-egui).

**How it was measured** (December 2026): cherrust 0.0.1 release build and CherryTree 1.7.2 from
the distribution, on Manjaro Linux (Cinnamon, X11), AMD Ryzen 7 5800H. Medians of 10 alternating
runs, with the same generated plain text content in `.crb` and `.ctb`, and a fresh temporary
configuration. Memory and threads were read 5 seconds after start.

**Read it with care:** these are warm starts; "window appears" can be slightly before the content
is fully drawn; only startup and idle were compared, not typing, scrolling or searching; and
CherryTree does far more than cherrust, so part of its cost pays for features left out here.

cherrust's own storage and search on the same 60 MB document (`make bench`): loading the tree
5 ms, saving one changed note 0.3 ms, searching all notes about 65 ms.

### GTK and egui

cherrust 0.0.5 (GTK 4) and 0.1.0 (egui) on the same computer, X11, default settings, medians of 3
runs (December 2026):

| | GTK 4 | egui |
|---|---|---|
| Note is drawn after start | 279 ms | **97 ms** |
| CPU time, first 2.5 s | 504 ms | **107 ms** |
| Memory (PSS) | **37 MB** | 58 MB |
| Memory (RSS) | **81 MB** | 175 MB |
| Graphics memory | **0 MB** | 46 MB |
| Key press to drawn, 10 KB note | 5.5 ms | 4.6 ms |
| Key press to drawn, 1 MB note | **5.3 ms** | 14.6 ms |
| CPU time, 2 s of scrolling, 10 KB note | 317 ms | 303 ms |
| CPU time, 2 s of scrolling, 1 MB note | **331 ms** | 1059 ms |

It starts faster and needs fewer libraries, but uses more memory and is slower in very large notes.

## Build and install

Needs Rust 1.95 or newer and SQLite, and OpenGL to run. Developed and tested on Manjaro with X11
only; the package names for other distributions are a guide.

```sh
# Arch / Manjaro
sudo pacman -S --needed rust sqlite base-devel
# Debian / Ubuntu (use rustup if the packaged Rust is too old)
sudo apt install build-essential pkg-config libsqlite3-dev
# Fedora
sudo dnf install rust cargo gcc make pkgconf-pkg-config sqlite-devel
```

```sh
make build                  # optimised build
make run FILE=notes.crb     # created if it does not exist
make check                  # formatting, clippy and tests, as in CI
make install                # to ~/.local: app, icon, menu entry, .crb file type
make uninstall              # removes them again; settings are kept
make                        # list all targets
```

File choosers come from the desktop portal, which needs `xdg-desktop-portal` and the backend of
your desktop. Most desktops install both.

## Using it
- Save with the Save button or Ctrl+S. With `"autosave": true` (off by default) changes are also
  written about a second after you pause.
- If the file cannot be saved (it was moved or deleted, is read only, or another program changed
  it), you are offered Save As, and when closing also Discard. The status bar shows the reason.
  A missing file is reported when you save or close even if you changed nothing.
- Rename a note with F2 or right click → Rename / Properties.
- Find in all notes: Ctrl+Shift+F.
- Take back a move with Ctrl+Z while the tree has focus, or Tree → Undo Move.
- With autosave off, or a delay of more than 5 seconds, unsaved changes are noted in
  `notes.crb.recovery` within a few seconds. The status bar tells if that is not possible.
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
  app as usual. Wayland cannot hide windows, so with this setting the app runs through XWayland.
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
| `autosave` | `false`, `true`; the pause before it is `autosave_delay_seconds` |
| `watch_file` | `false`, `true`: reload when another program changes the file |
| `continue_lists` | `true`, `false` |
| `close_on_escape` | `true`, `false` |
| `minimize_to_tray` | `false`, `true`: show a tray icon, and let Esc hide the window there |

Edits to the file apply at the next start, or when you toggle a view option. Shortcuts are written
as `"<Control>s"` or `"Ctrl+S"`; one that makes no sense is reported, and the default used. The file
may be a link, for example to your dotfiles.

A note's undo history has up to 100 steps, fewer for notes of more than 200 KB.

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
