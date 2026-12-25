//! Saving: by hand, automatically, under another name, and before leaving a
//! document. Every failed save ends in the same question, which always offers
//! a way out: another file, or (when leaving) discarding the changes.

use super::dialogs::Answer;
use super::files::{self, Pick};
use super::recovery::RECOVERY_DELAY;
use super::{App, CHECK_EVERY};
use cherrust::core::doc::Error;
use eframe::egui::ViewportCommand;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What to do once the changes are saved or given up.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    Nothing,
    Open(PathBuf),
    Create(PathBuf),
    /// Hide the window, and leave the tray icon.
    Hide,
    Quit,
}

impl App {
    /// Notes that the document changed. With autosave on, it is saved once
    /// the changes pause, or after ten seconds of nonstop changes.
    pub fn changed(&mut self) {
        if !self.dirty {
            self.refresh_title();
        }
        if !self.config.settings.autosave {
            return self.schedule_recovery();
        }
        let now = Instant::now();
        let seconds = self.config.settings.autosave_delay_seconds.max(1);
        let delay = Duration::from_secs(seconds.into());
        if delay > RECOVERY_DELAY {
            self.schedule_recovery();
        }
        self.autosave = match self.autosave {
            Some((_, since)) if since.elapsed() < Duration::from_secs(10) => {
                Some((now + delay, since))
            }
            Some(old) => Some(old),
            None => Some((now + delay, now)),
        };
    }

    pub(super) fn try_save(&mut self, force: bool) -> Result<(), Error> {
        self.sync();
        let backups = self.config.settings.backups;
        if let Some(doc) = self.doc.as_mut() {
            doc.save(backups, force)?;
        }
        self.editor.set_saved();
        Ok(())
    }

    pub(super) fn autosave_now(&mut self) {
        if self.is_dirty() {
            // An outside change, a missing or a read only file need a
            // decision, so that is left to a manual save. Until then the
            // changes go to the recovery file.
            let blocked = self
                .doc
                .as_ref()
                .is_none_or(|d| d.changed_on_disk() || d.is_read_only());
            if blocked {
                self.schedule_recovery();
            } else if let Err(e) = self.try_save(false) {
                if !std::mem::replace(&mut self.autosave_failed, true) {
                    self.error("Autosave failed", e);
                }
                self.schedule_recovery();
            } else {
                self.autosave_failed = false;
            }
        }
        self.refresh_title();
    }

    /// `force` overwrites outside changes. `leaving` adds the choice to
    /// discard the changes if saving fails.
    pub(super) fn save(&mut self, force: bool, leaving: bool, then: Then) {
        match self.try_save(force) {
            Ok(()) => {
                if force {
                    // Show what the other program added.
                    self.reload();
                }
                self.refresh_title();
                self.finish(then);
            }
            Err(e) => self.save_failed(e, leaving, then),
        }
    }

    pub(super) fn save_failed(&mut self, e: Error, leaving: bool, then: Then) {
        self.refresh_title();
        let (title, detail) = explain(&e);
        let answers = answers(&e, leaving, then);
        // Enter never overwrites the other program's changes.
        let default = answers
            .iter()
            .position(|(_, a)| matches!(a, Answer::SaveAs { .. }))
            .unwrap_or(0);
        self.ask(&title, detail, answers, default);
    }

    pub(super) fn save_as(&mut self, leaving: bool, then: Then) {
        let Some(path) = self.doc.as_ref().map(|d| d.path().to_path_buf()) else {
            return;
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let dialog = files::documents()
            .set_file_name(name)
            .set_directory(path.parent().unwrap_or(Path::new("/")));
        self.pick(dialog, Pick::SaveAs { leaving, then });
    }

    pub(super) fn save_to(&mut self, target: &Path, leaving: bool, then: Then) {
        self.sync();
        let Some(doc) = self.doc.as_mut() else { return };
        match doc.save_as(target) {
            Ok(lost) => {
                let saved = doc.path().to_path_buf();
                self.editor.set_saved();
                self.note_recent(&saved);
                self.refresh_title();
                if lost == 0 {
                    return self.finish(then);
                }
                let detail = format!(
                    "The old file was gone, so the text of {lost} notes that were not opened \
                     since the document was loaded could not be read. They are saved empty."
                );
                self.ask(
                    "Some notes are empty",
                    detail,
                    vec![("OK", Answer::Finish(then))],
                    0,
                );
            }
            Err(e) => self.save_failed(e, leaving, then),
        }
    }

    /// Goes on with `then` once unsaved changes are saved or given up.
    pub(super) fn leave_document(&mut self, then: Then) {
        let doc = self.doc.as_ref();
        let gone = doc.is_some_and(|d| !d.is_empty() && d.disk_stamp().is_none());
        if gone {
            // Even without changes, this may be the only copy left.
            self.save(false, true, then);
        } else if !self.is_dirty() {
            // Edits that were undone may have left a recovery file.
            self.discard_recovery();
            self.finish(then);
        } else if self.config.settings.autosave {
            self.save(false, true, then);
        } else {
            self.ask(
                "Save changes?",
                "The document has unsaved changes.",
                vec![
                    ("Cancel", Answer::Nothing),
                    ("Discard", Answer::Discard(then.clone())),
                    ("Save", Answer::Save(then)),
                ],
                2,
            );
        }
    }

    pub(super) fn finish(&mut self, then: Then) {
        match then {
            Then::Nothing => {}
            Then::Open(path) => self.open(&path),
            Then::Create(path) => self.create(&path),
            Then::Hide => self.hide_window(),
            Then::Quit => {
                self.remember_document();
                // A hidden window was remembered when it was hidden.
                if !self.in_tray {
                    self.remember_window();
                }
                self.closing = true;
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    pub fn answer(&mut self, answer: Answer) {
        match answer {
            Answer::Nothing => {}
            Answer::Finish(then) => self.finish(then),
            Answer::Discard(then) => {
                self.discard_recovery();
                self.finish(then);
            }
            Answer::Save(then) => self.save(false, true, then),
            Answer::SaveAs { leaving, then } => self.save_as(leaving, then),
            Answer::Overwrite { leaving, then } => self.save(true, leaving, then),
            Answer::Reload => self.reload(),
            Answer::Restore => self.restore(),
            Answer::DiscardFound => {
                if let Some(changes) = self.recovery.take() {
                    changes.discard();
                }
                // Another window may have left changes too.
                self.offer_recovery();
            }
            Answer::OfferNext => self.offer_recovery(),
            Answer::Import(file) => {
                self.import_recovery(&file);
                self.offer_recovery();
            }
            Answer::Picked(pick, path) => self.picked(pick, path),
            Answer::EmptyTrash => {
                let selected = self.editor.node();
                self.edit_tree(|doc| {
                    doc.empty_trash();
                    Ok(selected)
                });
            }
        }
    }

    /// Why changes are not being saved, if they cannot be. The file is
    /// checked at most every two seconds, and after `refresh_title`.
    pub(super) fn save_problem(&mut self) -> Option<&'static str> {
        if let Some((when, problem)) = self.problem
            && when.elapsed() < CHECK_EVERY
        {
            return problem;
        }
        let problem = self.doc.as_ref().and_then(|d| {
            let now = d.disk_stamp();
            if now.is_none() {
                Some("file missing")
            } else if now != d.known_stamp() {
                Some("file changed on disk")
            } else if d.is_read_only() {
                Some("read only file")
            } else {
                None
            }
        });
        self.problem = Some((Instant::now(), problem));
        problem
    }
}

/// The title and text of the question after a failed save.
fn explain(e: &Error) -> (String, String) {
    match e {
        Error::ChangedOnDisk => (
            "The file was changed by another program".into(),
            "Overwrite saves the notes you changed and your tree order over theirs; their other \
             changes stay. Save As does the same into a new file and leaves this one as they wrote it."
                .into(),
        ),
        Error::Missing => (
            "The document file is gone".into(),
            "It was moved or deleted. Save your notes to a new file.".into(),
        ),
        Error::ReadOnly => (
            "The document is read only".into(),
            "Save your changes to another file.".into(),
        ),
        e => (
            "Cannot save".into(),
            format!("{e}\n\nYou can save to another file instead."),
        ),
    }
}

/// The answers to a failed save, Cancel first. There is always a way to keep
/// the changes (Save As) and, when leaving, a way out (Discard).
fn answers(e: &Error, leaving: bool, then: Then) -> Vec<(&'static str, Answer)> {
    let mut answers = vec![("Cancel", Answer::Nothing)];
    if leaving {
        answers.push(("Discard", Answer::Discard(then.clone())));
    }
    let save_as = Answer::SaveAs {
        leaving,
        then: then.clone(),
    };
    answers.push(("Save As…", save_as));
    if matches!(e, Error::ChangedOnDisk) {
        answers.push(("Overwrite", Answer::Overwrite { leaving, then }));
    }
    answers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(e: Error, leaving: bool) -> Vec<&'static str> {
        let answers = answers(&e, leaving, Then::Quit);
        answers.into_iter().map(|(label, _)| label).collect()
    }

    #[test]
    fn a_failed_save_always_has_a_way_out() {
        assert_eq!(
            labels(Error::ChangedOnDisk, true),
            ["Cancel", "Discard", "Save As…", "Overwrite"]
        );
        assert_eq!(
            labels(Error::Missing, true),
            ["Cancel", "Discard", "Save As…"]
        );
        assert_eq!(labels(Error::ReadOnly, false), ["Cancel", "Save As…"]);
    }
}
