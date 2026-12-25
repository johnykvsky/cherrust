# Changelog

## 0.1.1

### Added
- `--help` and `--version`. An unknown option is an error; it used to make a document of that name.
- Shortcuts may be written as `Ctrl+S`, too. One that makes no sense is reported.
- The status bar tells when unsaved changes cannot be protected against a crash.
- A title bar on GNOME with Wayland.

### Changed
- A document whose file is gone is reported when saving or closing, also without changes.
- With an autosave delay of more than 5 seconds, changes are also noted in the recovery file.
- Notes of more than 200 KB keep fewer undo steps: 100 copies of a 1 MB note took about 190 MB.
- The tray icon and the theme of the desktop no longer hold up the window.
- The search result under the mouse is highlighted.

### Fixed
- Files called `notes.crb.new` are not deleted when `notes.crb` is created, saved under that name or
  converted.
- Exporting a note onto the open document is refused. It replaced all notes with that text.
- A failed export leaves the old file as it was.
- Settings and documents that are links stay links, and settings of other versions are kept.
- A damaged `state.json` is kept as `state.json.broken`.
- Documents whose name is not UTF-8 are remembered.
- A change made by another program while a document is being opened is noticed.

## 0.1.0

### Changed
- The interface uses egui instead of GTK 4 and GtkSourceView. The window appears about three times
  sooner, and building needs no GTK packages. It uses more memory, and typing and scrolling in notes
  of about 1 MB are slower. Documents, settings, themes and shortcuts stay the same.
- File choosers come from the desktop portal.
- With `minimize_to_tray` on Wayland, the app runs through XWayland, because Wayland cannot hide
  windows.
- Needs Rust 1.95.

### Removed
- Alt+letter no longer opens the menus.
- A tab character is always `tab_width` spaces wide, instead of reaching to the next tab stop.
- Bitmap fonts are not used. Characters that only such fonts have are shown as boxes.

## 0.0.5

### Added
- `"minimize_to_tray": true` shows an icon in the system tray, and Esc hides the window there
  instead of closing the app. Off by default.
- Enter or a double click on a note in the trash restores it.

### Changed
- Enter picks the safe answer when the file was changed by another program (Keep mine, or Save As
  instead of Overwrite) and when emptying the trash (Cancel).

### Fixed
- Opening a document puts the keyboard focus in the text, or in the tree when there are no notes. It
  was on the New document button.
- Changing the properties of a note from the tree keeps the focus on that note.

## 0.0.4

### Fixed
- Changes to a note can be saved when another program has deleted the note above it for good. The
  deleted note comes back; before, neither Overwrite nor Save As worked.
- A failed Save As leaves the document and the target file as they were.
- Backups, Save As and converted CherryTree documents get the permissions of the original. A
  private document no longer has backups that others can read.
- Two windows with the same document no longer overwrite each other's crash recovery file.
- Recovered changes that no longer fit the document do not replace earlier ones.
- Cancelling the file dialog of New or Open no longer costs the crash recovery of your changes: the
  file is chosen first.
- Export works with notes whose names differ only in upper and lower case on disks that ignore it.
- Enter in a list is left to the input method while it composes text.
- Several windows no longer overwrite each other's remembered notes.

### Added
- File → Import Recovered Notes adds the texts of changes that could not be restored as new notes.
- The menu shows which options are on.
- Ctrl+= and the keypad zoom, too.
- `make packages` lists newer versions of the dependencies.

### Changed
- Emptying the trash erases the texts from the file at the next save, and makes the file smaller.
- Themes may leave colours out; they come from the built-in theme.
- Expanded and selected notes are remembered for the 100 most recently used documents.
- The status bar checks the file at most every two seconds while the cursor moves.
- Needs Rust 1.92.

## 0.0.3

### Fixed
- A note deleted by another program is reported, instead of being shown as empty.

### Changed
- Backups and Save As copy the document through SQLite, so a copy is consistent even if another
  program writes meanwhile.
- Only the 50 most recently shown notes keep their text and undo history in memory, unless they
  have unsaved changes. Cursor positions are remembered. Export no longer loads every note.
- An unknown `tree_icons` value in `settings.json` is reported instead of quietly ignored.
- Clearer wording when the file was changed by another program.
- The sources follow `cargo fmt`, checked in CI.

## 0.0.2

### Fixed
- A document whose file was moved or deleted while open can be saved again: Save As writes it
  from memory. Notes never opened since the document was loaded are saved empty, and you are told
  how many.
- A failed save no longer keeps the window open for good: every failure offers Save As, and when
  closing also Discard. This covers autosave, read only files, a full disk and outside changes.
- Read only documents are recognised when opened and shown in the status bar; autosave skips them.
- Save As from a read only document no longer makes a read only copy.
- Find highlights the same matches that Next, Replace and the all-node search find.

### Changed
- While autosave cannot save, changes go to the recovery file.
- The status bar always says when the file is missing, changed on disk or read only, not only
  while the file is watched.

## 0.0.1

First version.
