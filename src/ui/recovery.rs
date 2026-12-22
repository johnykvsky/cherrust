//! Crash recovery: with autosave off, unsaved changes are noted on disk.

use super::{App, dialogs};
use cherrust::core::doc::{Doc, Found, ROOT, Recovery};
use gtk4::glib;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

/// How soon unsaved changes reach the recovery file.
const DELAY: Duration = Duration::from_secs(5);

impl App {
    pub(super) fn schedule_recovery(self: &Rc<Self>) {
        if self.recovery.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let source = glib::timeout_add_local_once(DELAY, move || {
            let Some(app) = weak.upgrade() else { return };
            app.recovery.take();
            app.sync();
            if let Some(Err(e)) = app.doc.borrow_mut().as_mut().map(Doc::write_recovery) {
                eprintln!("cannot write the recovery file: {e}");
            }
        });
        self.recovery.replace(Some(source));
    }

    pub(super) fn cancel_recovery(&self) {
        if let Some(source) = self.recovery.take() {
            source.remove();
        }
    }

    /// The unsaved changes are no longer wanted.
    pub(super) fn discard_recovery(&self) {
        self.cancel_recovery();
        if let Some(doc) = self.doc.borrow_mut().as_mut() {
            doc.remove_recovery();
        }
    }

    /// Offers the changes that were not saved when the app last stopped.
    pub(super) fn offer_recovery(self: &Rc<Self>) {
        let found = match self.doc.borrow().as_ref() {
            Some(doc) => doc.find_recovery(),
            None => return,
        };
        match found {
            Found::Nothing => {}
            Found::Unusable(kept) => {
                let detail = format!(
                    "The document has changed since they were made. You can add their texts as new \
                     notes, now or later with File → Import Recovered Notes. They are kept in {}",
                    kept.display()
                );
                let app = self.clone();
                dialogs::ask(
                    &self.window,
                    "Unsaved changes could not be restored",
                    &detail,
                    &["Later", "Add as New Notes"],
                    move |answer| {
                        if answer == 1 {
                            app.import_recovery(&kept);
                        }
                        app.offer_recovery();
                    },
                );
            }
            Found::Changes(changes) => {
                let app = self.clone();
                dialogs::choose(
                    &self.window,
                    "Restore unsaved changes?",
                    "cherrust stopped before these changes were saved.",
                    &["Restore", "Discard"],
                    0,
                    move |answer| {
                        if answer == 1 {
                            changes.discard();
                            // Another window may have left changes too.
                            app.offer_recovery();
                        } else {
                            app.restore(changes);
                        }
                    },
                );
            }
        }
    }

    /// Asks for a recovery file that was set aside, and imports it.
    pub(super) fn choose_recovery(self: &Rc<Self>) {
        let Some(path) = self.with_doc(|d| d.path().to_path_buf()) else {
            return;
        };
        let app = self.clone();
        dialogs::open_recovery(&self.window, path.parent(), move |file| {
            app.import_recovery(&file)
        });
    }

    /// Adds the texts of a recovery file as new notes.
    pub(super) fn import_recovery(self: &Rc<Self>, file: &Path) {
        self.sync();
        match self.with_doc_mut(|d| d.import_recovery(file)) {
            Some(Ok(0)) => dialogs::message(
                &self.window,
                "Nothing to import",
                "The file has no changed texts, only changes to the tree.",
            ),
            Some(Ok(_)) => {
                let added = self.with_doc(|d| d.children(ROOT).last().copied());
                self.tree.refresh(self, added.flatten());
                self.changed();
                self.update_title();
            }
            Some(Err(e)) => self.error("Cannot import the recovered notes", e),
            None => {}
        }
    }

    pub(super) fn restore(self: &Rc<Self>, changes: Recovery) {
        let expanded = self.tree.expanded().into_iter().collect();
        let selected = self.editor.node();
        self.editor.reset();
        let select = match self.doc.borrow_mut().as_mut() {
            Some(doc) => {
                doc.apply_recovery(changes);
                selected
                    .filter(|&n| doc.exists(n))
                    .or_else(|| doc.children(ROOT).first().copied())
            }
            None => return,
        };
        self.tree.load(self, expanded, select);
        self.update_title();
        self.changed();
    }
}
