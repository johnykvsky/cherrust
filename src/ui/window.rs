//! The window: menu bar, toolbar, panels and status bar.

use super::{App, short_path};
use super::{find, tree};
use eframe::egui::{
    Align, Button, CentralPanel, Frame, Label, Layout, Margin, MenuBar, Panel, RichText, Ui,
};

type Groups = &'static [&'static [(&'static str, &'static str)]];

const MENUS: &[(&str, Groups)] = &[
    (
        "File",
        &[
            &[
                ("New…", "new"),
                ("Open…", "open"),
                ("Open Recent", "open-recent"),
                ("Save", "save"),
                ("Save As…", "save-as"),
                ("Autosave", "toggle-autosave"),
                ("Watch File for Changes", "toggle-watch"),
            ],
            &[
                ("Export Node…", "export-node"),
                ("Export Node and Subnodes…", "export-subtree"),
                ("Export Whole Document…", "export-all"),
                ("Import Recovered Notes…", "import-recovery"),
            ],
            &[("Open Settings Folder", "open-config"), ("Quit", "quit")],
        ],
    ),
    (
        "Edit",
        &[
            &[("Undo", "undo"), ("Redo", "redo")],
            &[
                ("Delete Line", "delete-line"),
                ("Duplicate Line", "duplicate-line"),
                ("Move Line Up", "line-up"),
                ("Move Line Down", "line-down"),
            ],
            &[
                ("Find…", "find"),
                ("Replace…", "replace"),
                ("Find in All Nodes…", "find-all"),
                ("Find Next", "find-next"),
                ("Find Previous", "find-previous"),
            ],
        ],
    ),
    (
        "Tree",
        &[
            &[
                ("Add Node…", "add-node"),
                ("Add Subnode…", "add-subnode"),
                ("Duplicate Node", "duplicate-node"),
                ("Properties…", "node-properties"),
                ("Delete Node", "delete-node"),
                ("Trash…", "trash"),
            ],
            &[
                ("Move Up", "node-up"),
                ("Move Down", "node-down"),
                ("Move Left", "node-left"),
                ("Move Right", "node-right"),
                ("Undo Move", "undo-move"),
            ],
            &[
                ("Expand All", "expand-all"),
                ("Collapse All", "collapse-all"),
                ("Jump to Node…", "jump"),
            ],
        ],
    ),
    (
        "View",
        &[
            &[("Tree", "toggle-tree"), ("Toggle Focus", "toggle-focus")],
            &[
                ("Line Wrap", "toggle-wrap"),
                ("Line Numbers", "toggle-line-numbers"),
                ("Toolbar", "toggle-toolbar"),
            ],
            &[
                ("Automatic Theme", "theme-auto"),
                ("Light Theme", "theme-light"),
                ("Dark Theme", "theme-dark"),
            ],
            &[
                ("Tree Icons: Stars", "icons-stars"),
                ("Tree Icons: By Node Type", "icons-type"),
                ("Tree Icons: None", "icons-none"),
            ],
            &[
                ("Zoom In", "zoom-in"),
                ("Zoom Out", "zoom-out"),
                ("Reset Zoom", "zoom-reset"),
            ],
        ],
    ),
    ("Help", &[&[("About", "about")]]),
];

/// Toolbar buttons in groups, as (tooltip, action, icon).
const TOOLBAR: &[&[(&str, &str, &str)]] = &[
    &[
        ("New document", "new", "🗋"),
        ("Open", "open", "🗁"),
        ("Save", "save", "💾"),
    ],
    &[
        ("Add node", "add-node", "➕"),
        ("Add subnode", "add-subnode", "↳"),
        ("Delete node", "delete-node", "➖"),
        ("Trash", "trash", "🗑"),
    ],
    &[("Undo", "undo", "⟲"), ("Redo", "redo", "⟳")],
    &[
        ("Find", "find", "🔍"),
        ("Find and replace", "replace", "🔁"),
    ],
];

pub fn show(app: &mut App, ui: &mut Ui) {
    let c = app.colors;
    let bar = Frame::NONE
        .fill(c.window_bg)
        .inner_margin(Margin::symmetric(6, 3));
    let mut action = None;

    Panel::top("menu")
        .frame(bar)
        .show_separator_line(false)
        .show(ui, |ui| menu(app, ui, &mut action));
    if app.config.settings.toolbar {
        Panel::top("toolbar")
            .frame(bar)
            .show_separator_line(false)
            .show(ui, |ui| toolbar(app, ui, &mut action));
    }
    let status = app.status();
    Panel::bottom("status")
        .frame(bar)
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(status).small());
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(RichText::new(&app.path_shown).small()).truncate());
                });
            });
        });
    if app.tree_visible {
        let panel = Panel::left("tree")
            .frame(Frame::NONE.fill(c.tree_bg))
            .default_size(app.pane)
            .min_size(120.0)
            .resizable(true)
            .show(ui, |ui| tree::show(app, ui));
        app.pane = panel.response.rect.width();
    }
    if app.find.visible {
        Panel::bottom("find")
            .frame(bar)
            .show(ui, |ui| find::show(app, ui));
    }
    CentralPanel::default()
        .frame(Frame::NONE.fill(c.editor_bg))
        .show(ui, |ui| {
            let marks = app.find.marks(app.editor.text(), app.editor.revision);
            if app.editor.ui(ui, &app.config.settings, &app.colors, &marks) {
                app.changed();
            }
        });
    if let Some(action) = action {
        app.run(action);
    }
}

fn menu(app: &mut App, ui: &mut Ui, action: &mut Option<&'static str>) {
    let mut recent = None;
    MenuBar::new().ui(ui, |ui| {
        for &(title, groups) in MENUS {
            ui.menu_button(title, |ui| {
                for (i, group) in groups.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    for &(label, name) in *group {
                        if name == "open-recent" {
                            ui.menu_button(label, |ui| {
                                for path in &app.recent {
                                    if ui.button(short_path(path)).clicked() {
                                        recent = Some(path.clone());
                                    }
                                }
                                ui.separator();
                                if ui.button("Clear List").clicked() {
                                    *action = Some("clear-recent");
                                }
                            });
                            continue;
                        }
                        let text = match app.toggle_state(name) {
                            Some(true) => format!("☑ {label}"),
                            Some(false) => format!("☐ {label}"),
                            None => label.to_string(),
                        };
                        let button = Button::new(text).shortcut_text(app.key_label(name));
                        if ui.add(button).clicked() {
                            *action = Some(name);
                        }
                    }
                }
            });
        }
    });
    if let Some(path) = recent {
        app.open_recent(path);
    }
}

fn toolbar(app: &mut App, ui: &mut Ui, action: &mut Option<&'static str>) {
    ui.horizontal(|ui| {
        for (i, group) in TOOLBAR.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            for &(label, name, icon) in *group {
                let button = Button::new(RichText::new(icon).size(18.0)).frame_when_inactive(false);
                let key = app.key_label(name);
                let hint = if key.is_empty() {
                    label.to_string()
                } else {
                    format!("{label} ({key})")
                };
                if ui.add(button).on_hover_text(hint).clicked() {
                    *action = Some(name);
                }
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut on = app.config.settings.autosave;
            if ui
                .checkbox(&mut on, "Autosave")
                .on_hover_text("Save changes automatically")
                .clicked()
            {
                *action = Some("toggle-autosave");
            }
        });
    });
}
