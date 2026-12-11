//! The toolbar under the menu.

use cherrust::core::config::Settings;
use gtk::prelude::*;
use gtk4 as gtk;

/// Toolbar buttons in groups, as (tooltip, action, icon).
const TOOLBAR: &[&[(&str, &str, &str)]] = &[
    &[
        ("New document", "new", "document-new"),
        ("Open", "open", "document-open"),
        ("Save", "save", "document-save"),
    ],
    &[
        ("Add node", "add-node", "list-add"),
        ("Add subnode", "add-subnode", "format-indent-more"),
        ("Delete node", "delete-node", "list-remove"),
        ("Trash", "trash", "user-trash"),
    ],
    &[("Undo", "undo", "edit-undo"), ("Redo", "redo", "edit-redo")],
    &[
        ("Find", "find", "edit-find"),
        ("Find and replace", "replace", "edit-find-replace"),
    ],
];

/// The toolbar, and its autosave switch.
pub(super) fn build() -> (gtk::Box, gtk::CheckButton) {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    bar.add_css_class("toolbar");
    for (i, group) in TOOLBAR.iter().enumerate() {
        if i > 0 {
            bar.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        }
        for (label, action, icon) in group.iter() {
            let button = gtk::Button::from_icon_name(&format!("{icon}-symbolic"));
            button.set_widget_name(action);
            button.set_action_name(Some(&format!("win.{action}")));
            button.set_tooltip_text(Some(label));
            button.set_focus_on_click(false);
            button.add_css_class("flat");
            bar.append(&button);
        }
    }
    let autosave = gtk::CheckButton::with_label("Autosave");
    autosave.set_hexpand(true);
    autosave.set_halign(gtk::Align::End);
    autosave.set_focus_on_click(false);
    autosave.set_tooltip_text(Some("Save changes automatically"));
    bar.append(&autosave);
    (bar, autosave)
}

/// Sets each button's tooltip to its name and keyboard shortcut.
pub(super) fn add_shortcut_hints(bar: &gtk::Box, s: &Settings) {
    let mut child = bar.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        let button = TOOLBAR
            .iter()
            .flat_map(|g| g.iter())
            .find(|(_, action, _)| widget.widget_name() == *action);
        if let Some((label, action, _)) = button {
            let hint = gtk::accelerator_parse(s.shortcut(action))
                .map(|(k, m)| format!(" ({})", gtk::accelerator_get_label(k, m)))
                .unwrap_or_default();
            widget.set_tooltip_text(Some(&format!("{label}{hint}")));
        }
    }
}
