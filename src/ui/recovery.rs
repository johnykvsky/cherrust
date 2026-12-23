//! Crash recovery: with autosave off, unsaved changes are noted on disk.

use super::App;
use super::dialogs::Answer;
use cherrust::core::doc::{Doc, Found, ROOT};
use std::path::Path;
use std::time::{Duration, Instant};

/// How soon unsaved changes reach the recovery file.
const RECOVERY_DELAY: Duration = Duration::from_secs(5);

impl App {
    pub(super) fn schedule_recovery(&mut self) {
        self.recovery_due
            .get_or_insert_with(|| Instant::now() + RECOVERY_DELAY);
    }

    /// The unsaved changes are no longer wanted.
    pub(super) fn discard_recovery(&mut self) {
        self.recovery_due = None;
        if let Some(doc) = self.doc.as_mut() {
            doc.remove_recovery();
        }
    }

    pub(super) fn offer_recovery(&mut self) {
        match self.doc.as_ref().map(Doc::find_recovery) {
            None | Some(Found::Nothing) => {}
            Some(Found::Unusable(kept)) => {
                let detail = format!(
                    "The document has changed since they were made. You can add their texts as new \
                     notes, now or later with File → Import Recovered Notes. They are kept in {}",
                    kept.display()
                );
                self.ask(
                    "Unsaved changes could not be restored",
                    detail,
                    vec![
                        ("Later", Answer::OfferNext),
                        ("Add as New Notes", Answer::Import(kept)),
                    ],
                    1,
                );
            }
            Some(Found::Changes(changes)) => {
                self.recovery = Some(changes);
                self.ask(
                    "Restore unsaved changes?",
                    "cherrust stopped before these changes were saved.",
                    vec![
                        ("Restore", Answer::Restore),
                        ("Discard", Answer::DiscardFound),
                    ],
                    0,
                );
            }
        }
    }

    pub(super) fn restore(&mut self) {
        let (Some(changes), Some(mut doc)) = (self.recovery.take(), self.doc.take()) else {
            return;
        };
        doc.apply_recovery(changes);
        let expanded = std::mem::take(&mut self.tree.expanded);
        let selected = self.editor.node();
        self.load(doc, expanded, selected);
        self.focus_note();
        self.changed();
    }

    pub(super) fn import_recovery(&mut self, file: &Path) {
        self.sync();
        match self.doc.as_mut().map(|d| d.import_recovery(file)) {
            Some(Ok(0)) => self.message(
                "Nothing to import",
                "The file has no changed texts, only changes to the tree.",
            ),
            Some(Ok(_)) => {
                let added = self.doc.as_ref().and_then(|d| d.children(ROOT).last());
                self.refresh_tree(added.copied());
                self.changed();
            }
            Some(Err(e)) => self.error("Cannot import the recovered notes", e),
            None => {}
        }
    }
}
