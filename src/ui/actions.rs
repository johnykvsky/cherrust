//! The actions of the menu, the toolbar and the keyboard.

use super::dialogs::Dialog;
use super::files::{self, Pick};
use super::save::Then;
use super::{App, VERSION, edit, find, tree};
use cherrust::core::config::{self, TreeIcons};
use cherrust::core::doc::{Doc, ROOT};
use eframe::egui::{Event, Key, Popup};

/// Actions whose keys only apply while the editor has focus.
const EDITOR_ACTIONS: &[&str] = &[
    "undo",
    "redo",
    "delete-line",
    "duplicate-line",
    "line-up",
    "line-down",
];

impl App {
    /// Whether a menu check is on. None for ordinary actions.
    pub fn toggle_state(&self, action: &str) -> Option<bool> {
        let s = &self.config.settings;
        Some(match action {
            "toggle-autosave" => s.autosave,
            "toggle-watch" => s.watch_file,
            "toggle-tree" => self.tree_visible,
            "toggle-wrap" => s.line_wrap,
            "toggle-line-numbers" => s.line_numbers,
            "toggle-toolbar" => s.toolbar,
            "theme-auto" => s.theme == "auto",
            "theme-light" => s.theme == "light",
            "theme-dark" => s.theme == "dark",
            "icons-stars" => s.tree_icons == TreeIcons::Stars,
            "icons-type" => s.tree_icons == TreeIcons::Type,
            "icons-none" => s.tree_icons == TreeIcons::None,
            _ => return None,
        })
    }

    pub(super) fn edit_text(&mut self, change: impl FnOnce(&str, usize, usize) -> edit::Edited) {
        if self.editor.edit(&self.ctx, change) {
            self.changed();
        }
    }

    pub fn run(&mut self, name: &str) {
        let ctx = self.ctx.clone();
        match name {
            // The file is chosen first: cancelling that must not cost anything.
            "new" => {
                let dialog = files::documents().set_file_name("notes.crb");
                self.pick(dialog, Pick::New);
            }
            "open" => self.pick(files::documents(), Pick::Open),
            "save" => self.save(false, false, Then::Nothing),
            "save-as" => self.save_as(false, Then::Nothing),
            "quit" => self.leave_document(Then::Quit),
            "export-node" | "export-subtree" | "export-all" => self.export(name),
            "import-recovery" => {
                let folder = self.doc.as_ref().and_then(|d| d.path().parent());
                if let Some(folder) = folder {
                    let dialog = rfd::FileDialog::new()
                        .set_title("Import recovered notes")
                        .set_directory(folder);
                    self.pick(dialog, Pick::ImportRecovery);
                }
            }
            "clear-recent" => {
                if let Err(e) = config::clear_recent() {
                    self.error("Cannot clear the list", e);
                }
                self.recent.clear();
            }
            "undo" | "redo" => {
                if self.editor.step_history(&ctx, name == "redo") {
                    self.changed();
                }
            }
            "delete-line" => self.edit_text(edit::delete_line),
            "duplicate-line" => self.edit_text(edit::duplicate_line),
            "line-up" => self.edit_text(|t, a, b| edit::move_line(t, a, b, false)),
            "line-down" => self.edit_text(|t, a, b| edit::move_line(t, a, b, true)),
            "add-node" | "add-subnode" => {
                if self.doc.is_some() {
                    self.ask_properties("New node", Some(name == "add-subnode"));
                }
            }
            "duplicate-node" => {
                if let Some(node) = self.editor.node() {
                    self.edit_tree(|doc| doc.duplicate(node));
                }
            }
            "node-properties" => self.ask_properties("Node properties", None),
            "delete-node" => self.delete_node(),
            "trash" => {
                if self.doc.is_some() {
                    self.dialogs.push_back(Dialog::Trash { selected: 0 });
                }
            }
            "node-up" => self.move_node(Doc::move_up),
            "node-down" => self.move_node(Doc::move_down),
            "node-left" => self.move_node(Doc::move_left),
            "node-right" => self.move_node(Doc::move_right),
            "undo-move" => {
                let current = self.editor.node();
                self.edit_tree(|doc| Ok(doc.undo_move().or(current)));
            }
            "expand-all" => {
                if let Some(doc) = self.doc.as_ref() {
                    self.tree.expanded = doc.walk().into_iter().collect();
                    self.tree.rebuild(Some(doc));
                }
            }
            "collapse-all" => {
                self.tree.expanded.clear();
                self.tree.rebuild(self.doc.as_ref());
                let top = self.doc.as_ref().and_then(|d| {
                    let mut id = self.editor.node()?;
                    while d.parent(id) != ROOT {
                        id = d.parent(id);
                    }
                    Some(id)
                });
                if let Some(top) = top {
                    self.select(top);
                }
            }
            "find" => find::open(self, &ctx, false),
            "replace" => find::open(self, &ctx, true),
            "find-all" => find::open_all(self, &ctx),
            "find-next" => find::step(self, &ctx, true),
            "find-previous" => find::step(self, &ctx, false),
            "find-names" | "jump" => {
                if self.doc.is_some() {
                    self.dialogs.push_back(Dialog::Jump {
                        query: String::new(),
                        searched: None,
                        found: Vec::new(),
                        selected: 0,
                    });
                }
            }
            "toggle-tree" => self.tree_visible = !self.tree_visible,
            "toggle-focus" => {
                if self.editor.has_focus(&ctx) {
                    self.tree_visible = true;
                    self.tree.focus = true;
                } else {
                    self.editor.focus = true;
                }
            }
            "toggle-wrap" => self.change_settings(|s| s.line_wrap = !s.line_wrap),
            "toggle-line-numbers" => self.change_settings(|s| s.line_numbers = !s.line_numbers),
            "theme-auto" => self.change_settings(|s| s.theme = "auto".into()),
            "theme-light" => self.change_settings(|s| s.theme = "light".into()),
            "theme-dark" => self.change_settings(|s| s.theme = "dark".into()),
            "toggle-autosave" => {
                self.change_settings(|s| s.autosave = !s.autosave);
                if self.is_dirty() {
                    self.changed();
                }
            }
            "toggle-watch" => self.change_settings(|s| s.watch_file = !s.watch_file),
            "toggle-toolbar" => self.change_settings(|s| s.toolbar = !s.toolbar),
            "icons-stars" => self.change_settings(|s| s.tree_icons = TreeIcons::Stars),
            "icons-type" => self.change_settings(|s| s.tree_icons = TreeIcons::Type),
            "icons-none" => self.change_settings(|s| s.tree_icons = TreeIcons::None),
            "zoom-in" => {
                self.change_settings(|s| s.editor_font_size = (s.editor_font_size + 1).min(72));
            }
            "zoom-out" => self.change_settings(|s| {
                s.editor_font_size = s.editor_font_size.saturating_sub(1).max(6);
            }),
            "zoom-reset" => self.change_settings(|s| {
                s.editor_font_size = config::Settings::default().editor_font_size;
            }),
            "open-config" => {
                let open = if cfg!(target_os = "macos") {
                    "open"
                } else {
                    "xdg-open"
                };
                let opened = std::process::Command::new(open)
                    .arg(config::config_dir())
                    .spawn();
                if let Err(e) = opened {
                    self.error("Cannot open the settings folder", e);
                }
            }
            "about" => self.message(
                &format!("cherrust {VERSION}"),
                "Plain text hierarchical notes. MIT license.",
            ),
            _ => unreachable!("action {name}"),
        }
    }

    /// Runs the actions whose keys were pressed.
    pub(super) fn handle_keys(&mut self) {
        let ctx = self.ctx.clone();
        if self.is_asking() {
            return;
        }
        let in_editor = self.editor.has_focus(&ctx);
        let in_tree = ctx.memory(|m| m.has_focus(tree::id()));
        let keys = &self.keys;
        let mut actions = Vec::new();
        ctx.input_mut(|i| {
            let mut alt = false;
            i.events.retain(|e| {
                let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = e
                else {
                    // Alt+letter also arrives as text to type.
                    return !(alt && matches!(e, Event::Text(_)));
                };
                let found = keys.iter().find(|(k, action)| {
                    k.matches(*key, *modifiers)
                        && (in_editor
                            || !EDITOR_ACTIONS.contains(action)
                            || (in_tree && *action == "undo"))
                });
                let Some(&(_, action)) = found else {
                    return true;
                };
                alt |= modifiers.alt;
                // In the tree, the undo key takes back the last move.
                actions.push(if action == "undo" && in_tree {
                    "undo-move"
                } else {
                    action
                });
                false
            });
        });
        for action in actions {
            self.run(action);
            if action == "undo-move" && in_tree {
                self.tree.focus = true;
            }
        }
        // An open menu closes before anything else.
        if !self.is_asking()
            && !Popup::is_any_open(&ctx)
            && ctx.input_mut(|i| i.consume_key(Default::default(), Key::Escape))
        {
            if self.find.visible {
                find::close(self);
            } else if self.config.settings.close_on_escape {
                self.escape();
            } else {
                self.editor.focus = in_editor;
            }
        }
    }
}
