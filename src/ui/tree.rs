//! The node tree: a GtkListView, which only builds the visible rows.

use super::{App, gtk};
use cherrust::core::config::TreeIcons;
use cherrust::core::doc::{Kind, ROOT};
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

pub struct Tree {
    pub scroll: gtk::ScrolledWindow,
    view: gtk::ListView,
    selection: gtk::SingleSelection,
    model: RefCell<Option<gtk::TreeListModel>>,
    expanded: RefCell<HashSet<i64>>,
    /// Set while the model is rebuilt, to ignore selection changes.
    loading: Cell<bool>,
    icons: Cell<TreeIcons>,
}

fn id_of(object: &glib::Object) -> i64 {
    object
        .downcast_ref::<glib::BoxedAnyObject>()
        .map_or(ROOT, |o| *o.borrow::<i64>())
}

fn store(app: &App, parent: i64) -> gio::ListStore {
    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    if let Some(doc) = app.doc.borrow().as_ref() {
        let items: Vec<glib::BoxedAnyObject> = doc
            .children(parent)
            .iter()
            .map(|&id| glib::BoxedAnyObject::new(id))
            .collect();
        store.extend_from_slice(&items);
    }
    store
}

impl Tree {
    pub fn new() -> Tree {
        let selection = gtk::SingleSelection::new(None::<gio::ListModel>);
        let view = gtk::ListView::new(Some(selection.clone()), None::<gtk::ListItemFactory>);
        view.add_css_class("tree");
        let scroll = gtk::ScrolledWindow::builder()
            .child(&view)
            .width_request(120)
            .build();
        Tree {
            scroll,
            view,
            selection,
            model: Default::default(),
            expanded: Default::default(),
            loading: Cell::new(false),
            icons: Default::default(),
        }
    }

    /// Sets the icon style. True when it changed, and the rows then need a
    /// refresh.
    pub fn set_icons(&self, icons: TreeIcons) -> bool {
        self.icons.replace(icons) != icons && self.model.borrow().is_some()
    }

    /// Ids of expanded nodes, including ones hidden in collapsed branches.
    pub fn expanded(&self) -> Vec<i64> {
        self.capture();
        self.expanded.borrow().iter().copied().collect()
    }

    fn rows(&self) -> impl Iterator<Item = (u32, gtk::TreeListRow)> + '_ {
        let model = self.model.borrow().clone();
        (0..).map_while(move |i| Some((i, model.as_ref()?.row(i)?)))
    }

    fn capture(&self) {
        let mut expanded = self.expanded.borrow_mut();
        for (_, row) in self.rows() {
            let Some(item) = row.item() else { continue };
            if row.is_expanded() {
                expanded.insert(id_of(&item));
            } else {
                expanded.remove(&id_of(&item));
            }
        }
    }

    fn build(&self, app: &Rc<App>, select: Option<i64>) {
        self.loading.set(true);
        let root = store(app, ROOT);
        let weak = Rc::downgrade(app);
        let model = gtk::TreeListModel::new(root, false, false, move |item| {
            let app = weak.upgrade()?;
            let children = store(&app, id_of(item));
            (children.n_items() > 0).then(|| children.upcast())
        });
        self.model.replace(Some(model.clone()));

        // Make sure the selected node is visible.
        if let (Some(id), Some(doc)) = (select, app.doc.borrow().as_ref()) {
            let mut up = doc.parent(id);
            while up != ROOT {
                self.expanded.borrow_mut().insert(up);
                up = doc.parent(up);
            }
        }
        // Expanding a row inserts its children after it, so one pass is enough.
        let wanted = self.expanded.borrow().clone();
        let mut i = 0;
        let mut position = None;
        while let Some(row) = model.row(i) {
            if let Some(id) = row.item().map(|o| id_of(&o)) {
                if wanted.contains(&id) {
                    row.set_expanded(true);
                }
                if Some(id) == select {
                    position = Some(i);
                }
            }
            i += 1;
        }
        self.selection.set_model(Some(&model));
        if let Some(position) = position {
            self.selection.set_selected(position);
            self.view
                .scroll_to(position, gtk::ListScrollFlags::NONE, None);
        }
        self.loading.set(false);
        app.show_node(self.selected());
    }

    /// Shows a newly opened document.
    pub fn load(&self, app: &Rc<App>, expanded: HashSet<i64>, select: Option<i64>) {
        self.model.replace(None);
        self.expanded.replace(expanded);
        self.build(app, select);
    }

    /// Rebuilds after the tree changed.
    pub fn refresh(&self, app: &Rc<App>, select: Option<i64>) {
        self.capture();
        self.build(app, select);
    }

    pub fn expand_all(&self, app: &Rc<App>) {
        let all = app
            .doc
            .borrow()
            .as_ref()
            .map(|d| d.walk())
            .unwrap_or_default();
        let selected = self.selected();
        self.expanded.replace(all.into_iter().collect());
        self.build(app, selected);
    }

    pub fn collapse_all(&self, app: &Rc<App>) {
        let top = app.doc.borrow().as_ref().and_then(|d| {
            let mut id = self.selected()?;
            while d.parent(id) != ROOT {
                id = d.parent(id);
            }
            Some(id)
        });
        self.expanded.borrow_mut().clear();
        self.build(app, top);
    }

    pub fn selected(&self) -> Option<i64> {
        let row = self
            .selection
            .selected_item()?
            .downcast::<gtk::TreeListRow>()
            .ok()?;
        row.item().map(|o| id_of(&o))
    }

    /// Expands the way to a node and selects it.
    pub fn select(&self, app: &Rc<App>, id: i64) {
        let found = self
            .rows()
            .find(|(_, r)| r.item().is_some_and(|o| id_of(&o) == id));
        match found {
            Some((i, _)) => {
                self.selection.set_selected(i);
                self.view.scroll_to(i, gtk::ListScrollFlags::NONE, None);
                app.show_node(Some(id));
            }
            None => self.refresh(app, Some(id)),
        }
    }

    pub fn focus(&self) {
        let position = self.selection.selected();
        if position != gtk::INVALID_LIST_POSITION {
            self.view
                .scroll_to(position, gtk::ListScrollFlags::FOCUS, None);
        }
        self.view.grab_focus();
    }
}

/// The node whose row is at this point of the tree view.
fn node_at(view: &gtk::ListView, x: f64, y: f64) -> Option<i64> {
    let mut widget = view.pick(x, y, gtk::PickFlags::DEFAULT);
    // The click may hit the row beside its expander: look inside the row.
    while let Some(w) = widget.filter(|w| w != view.upcast_ref::<gtk::Widget>()) {
        let expander = w.clone().downcast::<gtk::TreeExpander>().ok();
        let expander = expander.or_else(|| w.first_child().and_downcast::<gtk::TreeExpander>());
        if let Some(row) = expander.and_then(|e| e.list_row()) {
            return row.item().map(|o| id_of(&o));
        }
        widget = w.parent();
    }
    None
}

/// The right click menu. It acts on the selected node.
fn context_menu(app: &Rc<App>) {
    let menu = gio::Menu::new();
    for group in [
        &[("_Rename / Properties…", "node-properties")][..],
        &[
            ("Add _Node…", "add-node"),
            ("Add _Subnode…", "add-subnode"),
            ("_Duplicate Node", "duplicate-node"),
            ("De_lete Node", "delete-node"),
        ],
        &[
            ("_Export Node…", "export-node"),
            ("Export with S_ubnodes…", "export-subtree"),
        ],
    ] {
        let section = gio::Menu::new();
        for (label, action) in group {
            section.append(Some(label), Some(&format!("win.{action}")));
        }
        menu.append_section(None, &section);
    }
    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_has_arrow(false);
    popover.set_halign(gtk::Align::Start);
    popover.set_parent(&app.tree.view);
    app.tree.view.connect_destroy(glib::clone!(
        #[weak]
        popover,
        move |_| popover.unparent()
    ));

    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(app);
    click.connect_pressed(move |gesture, _, x, y| {
        let Some(app) = weak.upgrade() else { return };
        gesture.set_state(gtk::EventSequenceState::Claimed);
        if let Some(id) = node_at(&app.tree.view, x, y) {
            app.tree.select(&app, id);
        }
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.popup();
    });
    app.tree.view.add_controller(click);
}

pub fn connect(app: &Rc<App>) {
    context_menu(app);
    let factory = gtk::SignalListItemFactory::new();
    let weak = Rc::downgrade(app);
    factory.connect_setup(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        let icon = gtk::Label::builder().width_chars(2).build();
        icon.add_css_class("node-icon");
        let label = gtk::Label::builder().xalign(0.0).hexpand(true).build();
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.append(&icon);
        content.append(&label);
        let expander = gtk::TreeExpander::builder().child(&content).build();
        item.set_child(Some(&expander));

        let source = gtk::DragSource::builder()
            .actions(gdk::DragAction::MOVE)
            .build();
        source.connect_prepare(glib::clone!(
            #[weak]
            item,
            #[upgrade_or]
            None,
            move |_, _, _| {
                let row = item.item()?.downcast::<gtk::TreeListRow>().ok()?;
                Some(gdk::ContentProvider::for_value(
                    &id_of(&row.item()?).to_value(),
                ))
            }
        ));
        expander.add_controller(source);

        // Drop on the upper or lower quarter places beside, else inside.
        let target = gtk::DropTarget::new(i64::static_type(), gdk::DragAction::MOVE);
        let weak = weak.clone();
        target.connect_drop(glib::clone!(
            #[weak]
            item,
            #[weak]
            expander,
            #[upgrade_or]
            false,
            move |_, value, _, y| {
                let (Some(app), Ok(moved)) = (weak.upgrade(), value.get::<i64>()) else {
                    return false;
                };
                let Some(over) = item
                    .item()
                    .and_downcast::<gtk::TreeListRow>()
                    .and_then(|r| r.item())
                    .map(|o| id_of(&o))
                else {
                    return false;
                };
                let part = y / f64::from(expander.height().max(1));
                // Rebuild after the drop has finished with these widgets.
                glib::idle_add_local_once(move || {
                    app.edit_tree(|doc| {
                        if over != moved {
                            let parent = doc.parent(over);
                            let index = doc
                                .children(parent)
                                .iter()
                                .position(|&n| n == over)
                                .unwrap_or(0);
                            if part < 0.25 {
                                doc.move_to(moved, parent, index);
                            } else if part > 0.75 {
                                doc.move_to(moved, parent, index + 1);
                            } else {
                                doc.move_to(moved, over, usize::MAX);
                            }
                        }
                        Ok(Some(moved))
                    });
                });
                true
            }
        ));
        expander.add_controller(target);
    });
    let weak = Rc::downgrade(app);
    factory.connect_bind(move |_, item| {
        let Some(app) = weak.upgrade() else { return };
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        let Some(row) = item.item().and_downcast::<gtk::TreeListRow>() else {
            return;
        };
        let Some(expander) = item.child().and_downcast::<gtk::TreeExpander>() else {
            return;
        };
        expander.set_list_row(Some(&row));
        let Some(icon) = expander
            .child()
            .and_then(|c| c.first_child())
            .and_downcast::<gtk::Label>()
        else {
            return;
        };
        let Some(label) = icon.next_sibling().and_downcast::<gtk::Label>() else {
            return;
        };
        let id = row.item().map_or(ROOT, |o| id_of(&o));
        if let Some(doc) = app.doc.borrow().as_ref() {
            label.set_text(doc.name(id));
            let style = app.tree.icons.get();
            icon.set_visible(style != TreeIcons::None);
            icon.set_text(match style {
                TreeIcons::Stars if doc.children(id).is_empty() => "☆",
                TreeIcons::Stars => "★",
                TreeIcons::Type => match doc.get(id).map(|p| p.kind).unwrap_or_default() {
                    Kind::Text => "≡",
                    Kind::Markdown => "M",
                    Kind::Json => "{}",
                },
                TreeIcons::None => "",
            });
        }
    });
    app.tree.view.set_factory(Some(&factory));

    let weak = Rc::downgrade(app);
    app.tree.selection.connect_selected_item_notify(move |_| {
        let Some(app) = weak.upgrade() else { return };
        if !app.tree.loading.get() {
            app.show_node(app.tree.selected());
        }
    });
    let weak = Rc::downgrade(app);
    app.tree.view.connect_activate(move |_, _| {
        if let Some(app) = weak.upgrade() {
            app.editor.view.grab_focus();
        }
    });

    // Delete, undo of a move, and left/right to collapse and expand.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(app);
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let Some(app) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        // In the tree, the editor's undo key takes back the last move.
        let undo = gtk::accelerator_parse(app.config.borrow().settings.shortcut("undo"));
        let mask = gtk::accelerator_get_default_mod_mask();
        if undo.is_some_and(|(k, m)| key.to_lower() == k && modifiers & mask == m) {
            app.run_action("undo-move");
            app.tree.focus();
            return glib::Propagation::Stop;
        }
        let held = gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SHIFT_MASK;
        if modifiers.intersects(held) {
            return glib::Propagation::Proceed;
        }
        let row = app
            .tree
            .selection
            .selected_item()
            .and_downcast::<gtk::TreeListRow>();
        match (key, row) {
            (gdk::Key::Delete, _) => app.delete_node(),
            (gdk::Key::Right, Some(row)) => row.set_expanded(true),
            (gdk::Key::Left, Some(row)) if row.is_expanded() => row.set_expanded(false),
            (gdk::Key::Left, Some(row)) => {
                if let Some(parent) = row.parent().and_then(|p| p.item()) {
                    app.tree.select(&app, id_of(&parent));
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    app.tree.view.add_controller(keys);
}
