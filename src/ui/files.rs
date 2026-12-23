//! File choosers, and what is done with the chosen files.

use super::App;
use super::dialogs::Answer;
use super::save::Then;
use cherrust::core::doc::ROOT;
use cherrust::core::export;
use eframe::egui::Context;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// What a chosen file is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    New,
    Open,
    SaveAs { leaving: bool, then: Then },
    ExportNode(i64),
    ExportTree(i64),
    ImportRecovery,
}

/// A file chooser of the desktop, waiting on its own thread.
pub struct Picker {
    pub pick: Pick,
    receiver: Receiver<Option<PathBuf>>,
}

pub fn documents() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter("cherrust documents", &["crb"])
}

impl Picker {
    pub fn start(ctx: &Context, dialog: rfd::FileDialog, pick: Pick) -> Picker {
        let (sender, receiver) = channel();
        let (ctx, kind) = (ctx.clone(), pick.clone());
        std::thread::spawn(move || {
            let path = match kind {
                Pick::New | Pick::SaveAs { .. } | Pick::ExportNode(_) => dialog.save_file(),
                Pick::Open | Pick::ImportRecovery => dialog.pick_file(),
                Pick::ExportTree(_) => dialog.pick_folder(),
            };
            let _ = sender.send(path);
            ctx.request_repaint();
        });
        Picker { pick, receiver }
    }

    /// None while the chooser is open.
    pub fn result(&self) -> Option<Option<PathBuf>> {
        match self.receiver.try_recv() {
            Ok(path) => Some(path),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(None),
        }
    }
}

impl App {
    pub(super) fn pick(&mut self, dialog: rfd::FileDialog, pick: Pick) {
        self.picker = Some(Picker::start(&self.ctx, dialog, pick));
    }

    pub(super) fn picked(&mut self, pick: Pick, mut path: PathBuf) {
        if matches!(pick, Pick::New | Pick::SaveAs { .. }) && path.extension().is_none() {
            path.set_extension("crb");
            // The file chooser only asked about the name without extension.
            if path.exists() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                return self.ask(
                    &format!("Replace {name}?"),
                    "A document with this name already exists. Replacing it erases its notes.",
                    vec![
                        ("Cancel", Answer::Nothing),
                        ("Replace", Answer::Picked(pick, path)),
                    ],
                    0,
                );
            }
        }
        match pick {
            Pick::New => self.leave_document(Then::Create(path)),
            Pick::Open => self.leave_document(Then::Open(path)),
            Pick::SaveAs { leaving, then } => self.save_to(&path, leaving, then),
            Pick::ImportRecovery => self.import_recovery(&path),
            Pick::ExportNode(node) => {
                if let Some(Err(e)) = self.doc.as_ref().map(|d| export::node(d, node, &path)) {
                    self.error("Export failed", e);
                }
            }
            Pick::ExportTree(root) => {
                match self.doc.as_ref().map(|d| export::tree(d, root, &path)) {
                    Some(Ok((target, count))) => {
                        self.message("Exported", format!("{count} files in {}", target.display()));
                    }
                    Some(Err(e)) => self.error("Export failed", e),
                    None => {}
                }
            }
        }
    }

    pub(super) fn export(&mut self, what: &str) {
        self.sync();
        let Some(doc) = self.doc.as_ref() else { return };
        let node = self.editor.node();
        if what == "export-node" {
            let Some((node, p)) = node.and_then(|n| Some((n, doc.get(n)?))) else {
                return;
            };
            let name = format!(
                "{}.{}",
                export::file_stem(&p.name),
                export::extension(p.kind)
            );
            let dialog = rfd::FileDialog::new().set_file_name(name);
            return self.pick(dialog, Pick::ExportNode(node));
        }
        let root = if what == "export-all" {
            Some(ROOT)
        } else {
            node
        };
        if let Some(root) = root {
            let dialog = rfd::FileDialog::new().set_title("Export into folder");
            self.pick(dialog, Pick::ExportTree(root));
        }
    }

    pub fn open_recent(&mut self, path: PathBuf) {
        if path.exists() {
            self.leave_document(Then::Open(path));
        } else {
            self.error(
                "Cannot open the document",
                format!("{} no longer exists", path.display()),
            );
        }
    }
}
