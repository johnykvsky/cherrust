//! Saving: by hand, automatically, under another name, and before leaving a
//! document. Every failed save ends in the same question, which always offers
//! a way out: another file, or (when leaving) discarding the changes.

use super::{App, dialogs};
use cherrust::core::config;
use cherrust::core::doc::{Doc, Error};
use gtk4::{glib, prelude::*};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// What runs once the changes are saved or given up.
type Then = Rc<dyn Fn(&Rc<App>)>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Choice {
    Cancel,
    Discard,
    SaveAs,
    Overwrite,
}

/// The title and text of the question after a failed save.
fn explain(e: &Error) -> (String, String) {
    match e {
        Error::ChangedOnDisk => (
            "The file was changed by another program".into(),
            "Overwrite saves the notes you changed and your tree order over theirs; their other changes \
             stay. Save As does the same into a new file and leaves this one as they wrote it."
                .into(),
        ),
        Error::Missing => (
            "The document file is gone".into(),
            "It was moved or deleted. Save your notes to a new file.".into(),
        ),
        Error::ReadOnly => ("The document is read only".into(), "Save your changes to another file.".into()),
        e => ("Cannot save".into(), format!("{e}\n\nYou can save to another file instead.")),
    }
}

/// The answers to a failed save, Cancel first. There is always a way to keep
/// the changes (Save As) and, when leaving, a way out (Discard).
fn choices(e: &Error, leaving: bool) -> Vec<(&'static str, Choice)> {
    let mut choices = vec![("Cancel", Choice::Cancel)];
    if leaving {
        choices.push(("Discard", Choice::Discard));
    }
    choices.push(("Save As…", Choice::SaveAs));
    if matches!(e, Error::ChangedOnDisk) {
        choices.push(("Overwrite", Choice::Overwrite));
    }
    choices
}

impl App {
    /// Copies the editor into the document and writes it.
    fn try_save(&self, force: bool) -> Result<(), Error> {
        self.sync();
        let backups = self.config.borrow().settings.backups;
        let result = self
            .with_doc_mut(|d| d.save(backups, force))
            .unwrap_or(Ok(()));
        if result.is_ok() {
            self.editor.set_saved();
        }
        result
    }

    /// Saves, then runs `then`.
    pub(super) fn save_then(self: &Rc<Self>, then: impl Fn(&Rc<App>) + 'static) {
        self.save_with(false, false, Rc::new(then));
    }

    /// `force` overwrites outside changes. `leaving` adds the choice to
    /// discard the changes if saving fails.
    fn save_with(self: &Rc<Self>, force: bool, leaving: bool, then: Then) {
        match self.try_save(force) {
            Ok(()) => {
                if force {
                    // Show what the other program added.
                    self.reload();
                }
                self.update_title();
                then(self);
            }
            Err(e) => self.save_failed(e, leaving, then),
        }
    }

    fn save_failed(self: &Rc<Self>, e: Error, leaving: bool, then: Then) {
        self.update_title();
        let (title, detail) = explain(&e);
        let choices = choices(&e, leaving);
        let labels: Vec<&str> = choices.iter().map(|&(label, _)| label).collect();
        // Enter never overwrites the other program's changes.
        let default = choices
            .iter()
            .position(|&(_, c)| c == Choice::SaveAs)
            .unwrap_or(0);
        let app = self.clone();
        dialogs::choose(
            &self.window,
            &title,
            &detail,
            &labels,
            default,
            move |answer| match choices
                .get(answer as usize)
                .map_or(Choice::Cancel, |&(_, c)| c)
            {
                Choice::Cancel => {}
                Choice::Discard => {
                    app.discard_recovery();
                    then(&app);
                }
                Choice::SaveAs => app.save_as_then(leaving, then),
                Choice::Overwrite => app.save_with(true, leaving, then),
            },
        );
    }

    /// Asks for a file, saves the document there and switches to it, then
    /// runs `then`. Works also when the current file is gone.
    pub(super) fn save_as_then(self: &Rc<Self>, leaving: bool, then: Then) {
        let Some(path) = self.with_doc(|d| d.path().to_path_buf()) else {
            return;
        };
        let file = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let app = self.clone();
        dialogs::save_file(&self.window, path.parent(), &file, move |target| {
            app.sync();
            let Some(result) = app.with_doc_mut(|d| {
                d.save_as(&target)
                    .map(|lost| (lost, d.path().to_path_buf()))
            }) else {
                return;
            };
            match result {
                Ok((lost, saved)) => {
                    app.editor.set_saved();
                    app.note_recent(&saved);
                    app.update_title();
                    if lost == 0 {
                        return then(&app);
                    }
                    let detail = format!(
                        "The old file was gone, so the text of {lost} notes that were not opened \
                         since the document was loaded could not be read. They are saved empty."
                    );
                    let app2 = app.clone();
                    dialogs::ask(
                        &app.window,
                        "Some notes are empty",
                        &detail,
                        &["OK"],
                        move |_| then(&app2),
                    );
                }
                Err(e) => app.save_failed(e, leaving, then),
            }
        });
    }

    /// Runs `then` once unsaved changes are saved or given up.
    pub(super) fn leave_document(self: &Rc<Self>, then: impl Fn(&Rc<App>) + 'static) {
        let then: Then = Rc::new(then);
        if !self.is_dirty() {
            // Edits that were undone may have left a recovery file.
            self.discard_recovery();
            then(self);
        } else if self.config.borrow().settings.autosave {
            self.save_with(false, true, then);
        } else {
            let app = self.clone();
            dialogs::ask(
                &self.window,
                "Save changes?",
                "The document has unsaved changes.",
                &["Cancel", "Discard", "Save"],
                move |answer| match answer {
                    1 => {
                        app.discard_recovery();
                        then(&app);
                    }
                    2 => app.save_with(false, true, then),
                    _ => {}
                },
            );
        }
    }

    pub(super) fn quit(self: &Rc<Self>) {
        self.leave_document(|app| {
            app.remember_document();
            // A hidden window was remembered when it was hidden.
            if !app.in_tray.get() {
                app.remember_window();
            }
            app.closing.set(true);
            app.window.close();
        });
    }

    /// Stores the size of the window and which document it shows.
    pub(super) fn remember_window(&self) {
        let document = self.with_doc(|d| d.path().to_path_buf());
        let stored = config::update_state(|state| {
            state.maximized = self.window.is_maximized();
            if !state.maximized {
                (state.width, state.height) = self.window.default_size();
            }
            state.tree_visible = self.tree.scroll.get_visible();
            if state.tree_visible {
                state.pane = self.paned.position();
            }
            if document.is_some() {
                state.last_document = document;
            }
        });
        if let Err(e) = stored {
            eprintln!("cannot save window state: {e}");
        }
    }

    // ----- autosave -----

    pub(super) fn cancel_autosave(&self) {
        if let Some((source, _)) = self.pending.take() {
            source.remove();
        }
    }

    /// Notes that the document changed. With autosave on, it is saved once
    /// the changes pause, or after ten seconds of nonstop changes.
    pub fn changed(self: &Rc<Self>) {
        let (on, delay) = {
            // Settings are being changed right now: nothing to schedule.
            let Ok(config) = self.config.try_borrow() else {
                return;
            };
            (
                config.settings.autosave,
                config.settings.autosave_delay_seconds.max(1),
            )
        };
        if !on {
            self.schedule_recovery();
            return;
        }
        let since = match self.pending.take() {
            Some((source, since)) if since.elapsed() < Duration::from_secs(10) => {
                source.remove();
                since
            }
            Some(old) => {
                self.pending.replace(Some(old));
                return;
            }
            None => Instant::now(),
        };
        let app = self.clone();
        let source = glib::timeout_add_local_once(Duration::from_secs(delay.into()), move || {
            app.pending.take();
            app.autosave_now();
        });
        self.pending.replace(Some((source, since)));
    }

    fn autosave_now(self: &Rc<Self>) {
        if !self.is_dirty() {
            return self.update_title();
        }
        // An outside change, a missing or a read only file need a decision,
        // so that is left to a manual save; the status bar says so. Until
        // then the changes go to the recovery file.
        let blocked = self
            .with_doc(|d| d.changed_on_disk() || d.is_read_only())
            .unwrap_or(true);
        if blocked {
            self.schedule_recovery();
        } else {
            match self.try_save(false) {
                Ok(()) => self.autosave_failed.set(false),
                Err(e) => {
                    if !self.autosave_failed.replace(true) {
                        self.error("Autosave failed", e);
                    }
                    self.schedule_recovery();
                }
            }
        }
        self.update_title();
    }

    /// For the status bar: why changes are not being saved, if they cannot be.
    /// Asked on every cursor move, so the file is checked at most every two
    /// seconds, and after `update_title`.
    pub(super) fn save_problem(&self) -> Option<&'static str> {
        if let Some((when, problem)) = self.problem.get()
            && when.elapsed() < Duration::from_secs(2)
        {
            return problem;
        }
        let problem = self
            .with_doc(|d: &Doc| {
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
            })
            .flatten();
        self.problem.set(Some((Instant::now(), problem)));
        problem
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Choice::*;

    fn kinds(e: Error, leaving: bool) -> Vec<Choice> {
        choices(&e, leaving).into_iter().map(|(_, c)| c).collect()
    }

    #[test]
    fn leaving_always_has_a_way_out() {
        assert_eq!(
            kinds(Error::ChangedOnDisk, true),
            [Cancel, Discard, SaveAs, Overwrite]
        );
        assert_eq!(kinds(Error::Missing, true), [Cancel, Discard, SaveAs]);
        assert_eq!(kinds(Error::ReadOnly, true), [Cancel, Discard, SaveAs]);
        assert_eq!(
            kinds(Error::Io(std::io::Error::other("disk full")), true),
            [Cancel, Discard, SaveAs]
        );
    }

    #[test]
    fn saving_by_hand_never_offers_discard() {
        assert_eq!(
            kinds(Error::ChangedOnDisk, false),
            [Cancel, SaveAs, Overwrite]
        );
        assert_eq!(kinds(Error::Missing, false), [Cancel, SaveAs]);
    }

    #[test]
    fn overwrite_only_after_an_outside_change() {
        for e in [Error::Missing, Error::ReadOnly, Error::NoSuchNote] {
            assert!(!kinds(e, true).contains(&Overwrite));
        }
    }

    #[test]
    fn other_errors_are_explained() {
        let (title, detail) = explain(&Error::Io(std::io::Error::other("disk full")));
        assert_eq!(title, "Cannot save");
        assert!(detail.starts_with("disk full"));
    }
}
