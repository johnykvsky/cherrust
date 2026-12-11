# Changelog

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
- A note deleted by another program is reported, instead of being shown as empty.

### Changed
- Backups and Save As copy the document through SQLite, so a copy is consistent even if another
  program writes meanwhile.
- While autosave cannot save, changes go to the recovery file.
- The status bar always says when the file is missing, changed on disk or read only, not only
  while the file is watched.
- Only the 50 most recently shown notes keep their text and undo history in memory, unless they
  have unsaved changes. Cursor positions are remembered.
- An unknown `tree_icons` value in `settings.json` is reported instead of quietly ignored.

## 0.0.1

First version.
