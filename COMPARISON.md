# Differences Between cherrust and CherryTree

**cherrust** is an independent hierarchical note-taking application for Linux inspired by [CherryTree](https://github.com/giuspen/cherrytree). While both organize notes in a tree stored in a single file, cherrust is deliberately much smaller, plain-text only, and tuned for instant startup and low resource usage.

---

## Summary Comparison

| Area | cherrust | CherryTree |
|---|---|---|
| **Language & UI toolkit** | Rust, egui | C++, GTKmm 3, GtkSourceView 3/4 |
| **Platforms** | Linux | Linux, Windows, macOS |
| **License** | MIT | GPLv3 |
| **Note types** | Plain text (`text`), `markdown`, `json` | Rich text, plain text, and dozens of syntax-highlighted code types |
| **Rich text & formatting** | None (plain text only) | Colors, fonts, headings, lists, alignments, links, strikethrough, sub/superscript |
| **Syntax highlighting** | Disabled by design (including bracket matching) | Full language syntax highlighting and bracket matching |
| **Embedded objects** | None | Images, tables, code boxes, LaTeX equations, attached files, anchors |
| **Document formats** | Single SQLite file (`.crb`) | SQLite (`.ctb`), XML (`.ctd`), multi-file directory, password-protected (`.ctx` / `.ctz`) |
| **Built-in encryption** | None | Password-protected 7-Zip archive containers (`.ctx` / `.ctz`) |
| **Deleted notes** | Built-in per-document **Trash** with restore | Immediate removal from tree (recoverable via undo or backup files) |
| **Shared / mirrored nodes** | Not supported (every node is independent) | Supported (`master_id` shared nodes) |
| **Configuration** | JSON files (`settings.json`, `themes/*.json`) | GUI Preferences dialog + `config.cfg` |
| **Import / Export** | Export to `.txt`, `.md`, `.json`; external `.ctb` converter script | Built-in import/export for HTML, PDF, Markdown, Plain Text, Zim, Tomboy, Leo, etc. |
| **5 000-note startup (60 MB)**, cherrust 0.0.1 with GTK 4 | ~274 ms, 1 process (~76 MB RSS) | ~1 180 ms, 4 processes (~116 MB RSS) |

---

## 1. Note Content and Editing

### Plain Text Only vs. Rich Text & Media
- **CherryTree** is primarily a rich-text and code organizer. Rich-text nodes can embed inline images, file attachments, editable grid tables, syntax-highlighted code boxes, LaTeX math boxes, hyperlinks to websites or other nodes, and text anchors.
- **cherrust** stores and edits **plain text only**. There is no rich text, inline formatting, embedded images, file attachments, tables, code boxes, or syntax highlighting.
- Every node in cherrust has one of three content types—`text`, `markdown`, or `json`—used to determine the exported file extension (`.txt`, `.md`, `.json`), optional type icons in the tree, and whether list auto-continuation applies.

### Editing Features
- **Smart list continuation:** In `text` and `markdown` nodes (disabled in `json` nodes), pressing `Enter` automatically continues bullet lists (`- `, `* `, `+ `), numbered lists (`1. `, `1) `), and task checklists (`- [ ] `, `- [x] `). Pressing `Enter` on an empty list item removes the marker and ends the list; `Shift+Enter` inserts a plain newline.
- **Per-node undo history:** Each visited node keeps its own editor buffer in memory while the document is open, preserving per-node cursor position and undo/redo history across node switches.
- **Line editing shortcuts:** Supports deleting lines (`Ctrl+K`), duplicating lines (`Ctrl+D`), and moving lines up/down (`Alt+Up` / `Alt+Down`).

---

## 2. Tree Structure and Node Management

- **Built-in Trash:** Deleting a node or subtree in cherrust soft-deletes it into an internal **Trash** stored inside the `.crb` database (`deleted` timestamp column). Trashed subtrees remain in the file across restarts and can be restored to their original parent and sibling position (or top level if the original parent was deleted) until the trash is explicitly emptied. CherryTree deletes nodes directly from the tree without a persistent in-document trash bin.
- **No shared nodes:** CherryTree allows creating shared (mirrored) nodes that point to the same underlying content (`master_id`). In cherrust, every node is independent; duplicating a node copies its properties and text.
- **Simpler node metadata:** cherrust nodes track `name`, `type` (`text` / `markdown` / `json`), `tags`, `read_only`, and `created` / `modified` / `deleted` timestamps. CherryTree additionally supports custom per-node icons, foreground/background node title colors, bookmarks, and excluding specific nodes from search.
- **Minimal tree icons:** cherrust offers three clean tree icon modes (`"stars"` where parents show a filled star, `"type"`, or `"none"`) rather than CherryTree's cherry color tiers and custom icon palette.

---

## 3. Storage Format, Backups, and File Safety

- **Incompatible file formats:** cherrust uses `.crb` (SQLite with `application_id = 0x43524231`, `user_version = 1`, and two `STRICT` tables: `node` and `body`). It cannot directly open CherryTree `.ctb`, `.ctd`, `.ctx`, or `.ctz` files.
- **Lazy body loading & incremental writes:** On startup, cherrust reads only the `node` table to build the tree (~5 ms on a 5 000-node / 60 MB file). Note texts in `body` are loaded from SQLite on demand when a node is opened, and saving writes only dirty nodes/bodies in a single transaction (~0.3 ms for one changed note).
- **External change detection & file watching:** Before saving, cherrust checks the file's modification time and size on disk so it will not silently overwrite edits made by another program. An optional `"watch_file": true` setting automatically reloads the document when changed externally.
- **Rotating backups & autosave:** Before the first write of a session, cherrust rotates up to `backups` copies (`notes.crb~`, `notes.crb~~`, etc., default 3). Autosave is optional (`false` by default, configurable delay in seconds).
- **Crash recovery:** With autosave off, unsaved changes are written to `notes.crb.recovery` and offered for restore after a crash.
- **No password encryption:** Unlike CherryTree's `.ctx`/`.ctz` archive encryption, cherrust does not include built-in encryption (disk- or filesystem-level encryption should be used instead).

---

## 4. Search and Navigation

- **Fuzzy quick-jump (`Ctrl+T`):** cherrust includes a fast fuzzy-matching jump dialog that ranks nodes by name and tags so you can switch notes from the keyboard without touching the mouse.
- **Streaming full-document search (`Ctrl+Shift+F`):** Searches across all node names, tags, and bodies with case-sensitivity, whole-word, and regular expression options. Unloaded note bodies are streamed directly from SQLite one by one without keeping all texts in RAM (~65 ms across 60 MB / 5 000 notes).
- **In-note find & replace (`Ctrl+F` / `Ctrl+H`):** Integrated bottom bar rather than floating modal dialogs, highlighting all matches in the open note.

---

## 5. Configuration, Theming, and UI

- **JSON configuration instead of a Preferences GUI:** CherryTree provides a multi-tabbed Preferences window stored in `config.cfg`. cherrust keeps the UI minimal and stores all settings and keybindings in human-readable JSON under XDG directories:
  - `~/.config/cherrust/settings.json` — fonts, editor options, autosave, backups, file watching, and customizable keyboard shortcuts.
  - `~/.config/cherrust/themes/*.json` — 13-color theme definitions (`dark`, `light`, `"auto"` to follow the desktop dark/light preference, or custom theme files).
  - `~/.local/state/cherrust/` — window geometry, split pane width, recent files (`recent.json`), and per-document expanded/selected nodes (`state.json`).
- **Quick exit on `Esc`:** By default (`"close_on_escape": true`), pressing `Esc` when no menu, dialog, or find bar is open saves (or prompts if unsaved) and closes the app—handy for scratchpad workflows.

---

## 6. Performance and Architecture

- Built in **Rust** with **egui**, drawn with OpenGL. Until 0.0.5 it used GTK 4; the numbers here were measured with that version, 0.0.1. The [README](README.md#gtk-and-egui) shows what the move changed.
- Startup time stays roughly constant (~274–282 ms) whether opening 10 notes or 5 000 notes (60 MB), whereas CherryTree's startup scales with document size (~348 ms for 10 notes vs. ~1 180 ms for 5 000 notes).
- Runs in a single process with fewer threads and lower memory usage, largely because features like rich text, embedded media, spellcheck, and syntax highlighting are omitted by design.

---

## 7. Migrating from CherryTree

cherrust includes a standalone Python 3 conversion script (`tools/ctb2crb.py`) that reads an unencrypted CherryTree SQLite document (`.ctb`) without modifying it and produces a `.crb` file:

```sh
tools/ctb2crb.py notes.ctb        # writes notes.crb
```

When converting:
- **Preserved:** Tree hierarchy, node order, node names, tags, read-only flags, creation/modification timestamps, plain text, markdown, and JSON nodes.
- **Converted to plain text / Markdown:**
  - Rich-text formatting (colors, fonts, bold/italic) is stripped to plain text; web links whose URL differs from their label become `label <url>`.
  - Code boxes become fenced Markdown code blocks (` ```lang `).
  - Tables become Markdown tables.
  - Embedded LaTeX equations are kept as LaTeX source text.
  - A rich-text node containing a code box, table, or equation is marked `markdown`.
  - Syntax-highlighted code nodes become `text` nodes with their programming language appended to `tags`.
  - Shared (`master_id`) nodes are turned into independent copies.
- **Dropped / Not supported:**
  - Embedded images and attached files are **not** copied (replaced by `[removed image]` or `[removed file: <name>]` placeholders).
  - XML documents (`.ctd`) and password-protected documents (`.ctx`, `.ctz`) are not supported by the converter (export/save them as unencrypted `.ctb` in CherryTree first).
