//! Message boxes, file choosers, node properties and the jump window.

use super::{App, gtk};
use cherrust::core::doc::{Kind, Props};
use cherrust::core::search;
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub fn message(parent: &gtk::ApplicationWindow, title: &str, detail: &str) {
    gtk::AlertDialog::builder()
        .message(title)
        .detail(detail)
        .modal(true)
        .build()
        .show(Some(parent));
}

/// Asks a question. The first button is the answer for Escape, the last one
/// for Enter.
pub fn ask(
    parent: &gtk::ApplicationWindow,
    title: &str,
    detail: &str,
    buttons: &[&str],
    then: impl FnOnce(i32) + 'static,
) {
    choose(parent, title, detail, buttons, buttons.len() - 1, then);
}

/// Like `ask`, with `default` as the button for Enter.
pub fn choose(
    parent: &gtk::ApplicationWindow,
    title: &str,
    detail: &str,
    buttons: &[&str],
    default: usize,
    then: impl FnOnce(i32) + 'static,
) {
    let dialog = gtk::AlertDialog::builder()
        .message(title)
        .detail(detail)
        .buttons(buttons)
        .cancel_button(0)
        .default_button(default as i32)
        .modal(true)
        .build();
    dialog.choose(Some(parent), gio::Cancellable::NONE, move |answer| {
        then(answer.unwrap_or(0))
    });
}

/// Rows of a list of strings, one line each, shortened where `ellipsize` says.
pub fn line_factory(ellipsize: gtk::pango::EllipsizeMode) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let label = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(ellipsize)
            .build();
        item.downcast_ref::<gtk::ListItem>()
            .unwrap()
            .set_child(Some(&label));
    });
    factory.connect_bind(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        if let (Some(text), Some(label)) = (
            item.item().and_downcast::<gtk::StringObject>(),
            item.child().and_downcast::<gtk::Label>(),
        ) {
            label.set_text(&text.string());
        }
    });
    factory
}

fn file_dialog() -> gtk::FileDialog {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("cherrust documents (*.crb)"));
    filter.add_suffix("crb");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    gtk::FileDialog::builder()
        .filters(&filters)
        .modal(true)
        .build()
}

pub fn open_file(parent: &gtk::ApplicationWindow, then: impl FnOnce(PathBuf) + 'static) {
    file_dialog().open(Some(parent), gio::Cancellable::NONE, move |file| {
        if let Some(path) = file.ok().and_then(|f| f.path()) {
            then(path);
        }
    });
}

/// Asks for a recovery file that was set aside.
pub fn open_recovery(
    parent: &gtk::ApplicationWindow,
    folder: Option<&Path>,
    then: impl FnOnce(PathBuf) + 'static,
) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("Recovered changes (*.recovery-old)"));
    filter.add_pattern("*.recovery-old*");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let dialog = gtk::FileDialog::builder()
        .title("Import recovered notes")
        .filters(&filters)
        .modal(true)
        .build();
    if let Some(folder) = folder {
        dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
    }
    dialog.open(Some(parent), gio::Cancellable::NONE, move |file| {
        if let Some(path) = file.ok().and_then(|f| f.path()) {
            then(path);
        }
    });
}

pub fn save_file(
    parent: &gtk::ApplicationWindow,
    folder: Option<&Path>,
    name: &str,
    then: impl FnOnce(PathBuf) + 'static,
) {
    let dialog = file_dialog();
    dialog.set_initial_name(Some(name));
    if let Some(folder) = folder {
        dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
    }
    let owner = parent.clone();
    dialog.save(Some(parent), gio::Cancellable::NONE, move |file| {
        let Some(mut path) = file.ok().and_then(|f| f.path()) else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("crb");
            // The file chooser only asked about the name without extension.
            if path.exists() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let title = format!("Replace {name}?");
                let detail =
                    "A document with this name already exists. Replacing it erases its notes.";
                choose(
                    &owner,
                    &title,
                    detail,
                    &["Cancel", "Replace"],
                    0,
                    move |answer| {
                        if answer == 1 {
                            then(path);
                        }
                    },
                );
                return;
            }
        }
        then(path);
    });
}

pub fn pick_folder(
    parent: &gtk::ApplicationWindow,
    title: &str,
    then: impl FnOnce(PathBuf) + 'static,
) {
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
    dialog.select_folder(Some(parent), gio::Cancellable::NONE, move |file| {
        if let Some(path) = file.ok().and_then(|f| f.path()) {
            then(path);
        }
    });
}

pub fn save_any(parent: &gtk::ApplicationWindow, name: &str, then: impl FnOnce(PathBuf) + 'static) {
    let dialog = gtk::FileDialog::builder()
        .modal(true)
        .initial_name(name)
        .build();
    dialog.save(Some(parent), gio::Cancellable::NONE, move |file| {
        if let Some(path) = file.ok().and_then(|f| f.path()) {
            then(path);
        }
    });
}

fn window(parent: &gtk::ApplicationWindow, title: &str, width: i32, height: i32) -> gtk::Window {
    let w = gtk::Window::builder()
        .title(title)
        .transient_for(parent)
        .modal(true)
        .default_width(width)
        .default_height(height)
        .build();
    let keys = gtk::EventControllerKey::new();
    let weak = w.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| match (key, weak.upgrade()) {
        (gdk::Key::Escape, Some(w)) => {
            w.close();
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    w.add_controller(keys);
    w
}

pub fn properties(
    parent: &gtk::ApplicationWindow,
    title: &str,
    current: &Props,
    then: impl Fn(Props) + 'static,
) {
    let w = window(parent, title, 360, -1);
    let name_entry = gtk::Entry::builder()
        .text(&current.name)
        .activates_default(true)
        .hexpand(true)
        .build();
    let types: Vec<&str> = Kind::ALL.iter().map(|k| k.as_str()).collect();
    let type_list = gtk::DropDown::from_strings(&types);
    type_list.set_selected(
        Kind::ALL
            .iter()
            .position(|&k| k == current.kind)
            .unwrap_or(0) as u32,
    );
    let tags_entry = gtk::Entry::builder()
        .text(&current.tags)
        .activates_default(true)
        .build();
    let ro = gtk::CheckButton::with_label("Read only");
    ro.set_active(current.read_only);

    let grid = gtk::Grid::builder()
        .row_spacing(8)
        .column_spacing(8)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    for (i, (label, field)) in [
        ("Name", name_entry.upcast_ref::<gtk::Widget>()),
        ("Type", type_list.upcast_ref()),
        ("Tags", tags_entry.upcast_ref()),
    ]
    .into_iter()
    .enumerate()
    {
        grid.attach(
            &gtk::Label::builder().label(label).xalign(0.0).build(),
            0,
            i as i32,
            1,
            1,
        );
        grid.attach(field, 1, i as i32, 1, 1);
    }
    grid.attach(&ro, 1, 3, 1, 1);
    let ok = gtk::Button::builder()
        .label("OK")
        .halign(gtk::Align::End)
        .build();
    grid.attach(&ok, 1, 4, 1, 1);
    w.set_child(Some(&grid));
    w.set_default_widget(Some(&ok));

    let weak = w.downgrade();
    ok.connect_clicked(move |_| {
        let name = name_entry.text().trim().to_string();
        if name.is_empty() {
            name_entry.grab_focus();
            return;
        }
        let kind = Kind::ALL
            .get(type_list.selected() as usize)
            .copied()
            .unwrap_or_default();
        let result = Props {
            name,
            kind,
            tags: tags_entry.text().into(),
            read_only: ro.is_active(),
        };
        if let Some(w) = weak.upgrade() {
            w.close();
        }
        then(result);
    });
    w.present();
}

/// Lists deleted nodes, to restore them or remove them for good.
pub fn trash(app: &Rc<App>) {
    let entries: Vec<(i64, String)> = match app.doc.borrow().as_ref() {
        Some(doc) => doc
            .trash()
            .into_iter()
            .map(|(id, when)| {
                let date = glib::DateTime::from_unix_local(when)
                    .and_then(|d| d.format("%Y-%m-%d %H:%M"))
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                (id, format!("{date}   {}", doc.breadcrumb(id)))
            })
            .collect(),
        None => return,
    };
    let w = window(&app.window, "Trash", 500, 400);
    let lines: Vec<&str> = entries.iter().map(|(_, line)| line.as_str()).collect();
    let selection = gtk::SingleSelection::new(Some(gtk::StringList::new(&lines)));
    let factory = line_factory(gtk::pango::EllipsizeMode::Middle);
    let list = gtk::ListView::new(Some(selection.clone()), Some(factory));
    let restore = gtk::Button::with_label("Restore");
    let empty = gtk::Button::with_label("Empty trash…");
    restore.set_sensitive(!entries.is_empty());
    empty.set_sensitive(!entries.is_empty());
    let buttons = gtk::Box::builder()
        .spacing(6)
        .halign(gtk::Align::End)
        .margin_top(6)
        .margin_bottom(6)
        .margin_end(6)
        .build();
    buttons.append(&empty);
    buttons.append(&restore);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(
        &gtk::ScrolledWindow::builder()
            .child(&list)
            .vexpand(true)
            .build(),
    );
    root.append(&buttons);
    w.set_child(Some(&root));
    w.set_default_widget(Some(&restore));

    // Enter or a double click on a row restores it, like the button.
    let button = restore.clone();
    list.connect_activate(move |_, _| button.emit_clicked());
    let (a, weak) = (app.clone(), w.downgrade());
    restore.connect_clicked(move |_| {
        let Some(&(id, _)) = entries.get(selection.selected() as usize) else {
            return;
        };
        if let Some(w) = weak.upgrade() {
            w.close();
        }
        a.edit_tree(|doc| {
            doc.restore(id);
            Ok(Some(id))
        });
    });
    let (a, weak) = (app.clone(), w.downgrade());
    empty.connect_clicked(move |_| {
        if let Some(w) = weak.upgrade() {
            w.close();
        }
        let app = a.clone();
        choose(
            &a.window,
            "Empty the trash?",
            "The deleted nodes cannot be brought back, except from a backup.",
            &["Cancel", "Empty"],
            0,
            move |answer| {
                if answer == 1 {
                    let selected = app.editor.node();
                    app.edit_tree(|doc| {
                        doc.empty_trash();
                        Ok(selected)
                    });
                }
            },
        );
    });
    w.present();
}

/// Type part of a name or tag, then Enter jumps to the node.
pub fn jump(app: &Rc<App>) {
    if app.doc.borrow().is_none() {
        return;
    }
    let w = window(&app.window, "Jump to node", 500, 400);
    let entry = gtk::SearchEntry::builder()
        .placeholder_text("Node name or tag")
        .build();
    let names = gtk::StringList::new(&[]);
    let selection = gtk::SingleSelection::new(Some(names.clone()));
    let factory = line_factory(gtk::pango::EllipsizeMode::Middle);
    let list = gtk::ListView::new(Some(selection.clone()), Some(factory));
    let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
    root.append(&entry);
    root.append(
        &gtk::ScrolledWindow::builder()
            .child(&list)
            .vexpand(true)
            .build(),
    );
    w.set_child(Some(&root));

    let ids: Rc<RefCell<Vec<i64>>> = Default::default();
    let fill = {
        let (app, ids, names) = (app.clone(), ids.clone(), names.clone());
        move |query: &str| {
            let doc = app.doc.borrow();
            let Some(doc) = doc.as_ref() else { return };
            let found = search::names(doc, query, 200);
            let lines: Vec<String> = found.iter().map(|&id| doc.breadcrumb(id)).collect();
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            ids.replace(found);
            names.splice(0, names.n_items(), &lines);
        }
    };
    fill("");
    entry.connect_changed(move |e| fill(&e.text()));

    let go = {
        let (app, ids, weak) = (app.clone(), ids.clone(), w.downgrade());
        move |index: u32| {
            let Some(&id) = ids.borrow().get(index as usize) else {
                return;
            };
            if let Some(w) = weak.upgrade() {
                w.close();
            }
            app.tree.select(&app, id);
            app.editor.view.grab_focus();
        }
    };
    let (run, chosen) = (go.clone(), selection.clone());
    entry.connect_activate(move |_| run(chosen.selected()));
    list.connect_activate(move |_, i| go(i));

    // Up and down move the selection while typing.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |_, key, _, _| {
        // With no matches nothing is selected, and there is nowhere to go.
        let Some(last) = selection.n_items().checked_sub(1) else {
            return glib::Propagation::Proceed;
        };
        let current = selection.selected();
        let next = match key {
            gdk::Key::Down => current.saturating_add(1).min(last),
            gdk::Key::Up => current.saturating_sub(1),
            _ => return glib::Propagation::Proceed,
        };
        selection.set_selected(next);
        list.scroll_to(next, gtk::ListScrollFlags::NONE, None);
        glib::Propagation::Stop
    });
    entry.add_controller(keys);
    w.present();
    entry.grab_focus();
}

pub fn about(parent: &gtk::ApplicationWindow) {
    gtk::AboutDialog::builder()
        .program_name("cherrust")
        .version(env!("CARGO_PKG_VERSION"))
        .comments("Plain text hierarchical notes")
        .license_type(gtk::License::MitX11)
        .transient_for(parent)
        .modal(true)
        .build()
        .present();
}
