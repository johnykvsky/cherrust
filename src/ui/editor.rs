//! The text editor. Each node keeps its own buffer, so undo is per node.

use super::{App, gtk, theme};
use cherrust::core::config::{Settings, Theme};
use cherrust::core::doc::{Doc, Error, Kind};
use cherrust::core::lists::{self, Enter};
use gtk::{gdk, glib};
use sourceview5::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::{Rc, Weak};

/// Buffers kept for notes not shown. Beyond this, the least recently shown
/// ones without unsaved changes are dropped, with their undo history.
const MAX_BUFFERS: usize = 50;

pub struct Editor {
    pub view: sourceview5::View,
    pub scroll: gtk::ScrolledWindow,
    /// Buffers by node id.
    buffers: RefCell<HashMap<i64, sourceview5::Buffer>>,
    /// Nodes in the order they were last shown, oldest first.
    shown: RefCell<VecDeque<i64>>,
    /// Cursor offsets of notes whose buffers were dropped.
    cursors: RefCell<HashMap<i64, i32>>,
    node: Cell<Option<i64>>,
    /// Nodes edited since the last `sync`. The buffer's "modified" flag cannot
    /// tell: undo clears it although the document may hold the undone text.
    unsynced: Rc<RefCell<HashSet<i64>>>,
    scheme: RefCell<Option<sourceview5::StyleScheme>>,
    highlight_line: Cell<bool>,
    continue_lists: Cell<bool>,
    /// False for JSON nodes.
    lists_apply: Cell<bool>,
    /// An input method is composing text, and Enter belongs to it.
    composing: Cell<bool>,
    shortcuts: RefCell<Option<gtk::ShortcutController>>,
    app: Rc<RefCell<Weak<App>>>,
}

fn text_of(buffer: &sourceview5::Buffer) -> String {
    let (start, end) = buffer.bounds();
    buffer.text(&start, &end, true).into()
}

impl Editor {
    pub fn new() -> Editor {
        let view = sourceview5::View::new();
        view.add_css_class("editor");
        view.set_left_margin(6);
        view.set_right_margin(6);
        view.set_bottom_margin(40);
        let scroll = gtk::ScrolledWindow::builder()
            .child(&view)
            .vexpand(true)
            .hexpand(true)
            .build();
        Editor {
            view,
            scroll,
            buffers: Default::default(),
            shown: Default::default(),
            cursors: Default::default(),
            node: Cell::new(None),
            unsynced: Default::default(),
            scheme: Default::default(),
            highlight_line: Cell::new(true),
            continue_lists: Cell::new(true),
            lists_apply: Cell::new(true),
            composing: Cell::new(false),
            shortcuts: Default::default(),
            app: Default::default(),
        }
    }

    pub fn apply(&self, s: &Settings, t: &Theme) {
        let v = &self.view;
        v.set_wrap_mode(if s.line_wrap {
            gtk::WrapMode::WordChar
        } else {
            gtk::WrapMode::None
        });
        v.set_show_line_numbers(s.line_numbers);
        v.set_highlight_current_line(s.highlight_current_line);
        v.set_auto_indent(s.auto_indent);
        v.set_tab_width(s.tab_width.clamp(1, 32));
        v.set_insert_spaces_instead_of_tabs(s.spaces_instead_of_tabs);
        self.highlight_line.set(s.highlight_current_line);
        self.continue_lists.set(s.continue_lists);
        self.scheme.replace(theme::scheme(t));
        for buffer in self.buffers.borrow().values() {
            buffer.set_style_scheme(self.scheme.borrow().as_ref());
        }
        if let Some(buffer) = self.buffer() {
            buffer.set_style_scheme(self.scheme.borrow().as_ref());
        }
    }

    pub fn set_shortcuts(&self, s: &Settings, actions: &[&str]) {
        if let Some(old) = self.shortcuts.take() {
            self.view.remove_controller(&old);
        }
        let controller = gtk::ShortcutController::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        for action in actions {
            if let Some(trigger) = gtk::ShortcutTrigger::parse_string(s.shortcut(action)) {
                let run = gtk::NamedAction::new(&format!("win.{action}"));
                controller.add_shortcut(gtk::Shortcut::new(Some(trigger), Some(run)));
            }
        }
        self.view.add_controller(controller.clone());
        self.shortcuts.replace(Some(controller));
    }

    /// Handles Enter on a list line. False leaves it to the text view.
    pub(super) fn enter_in_list(&self) -> bool {
        if self.composing.get()
            || !self.continue_lists.get()
            || !self.lists_apply.get()
            || !self.view.is_editable()
        {
            return false;
        }
        let buffer = self.view.buffer();
        if buffer.has_selection() {
            return false;
        }
        let mut cursor = buffer.iter_at_mark(&buffer.get_insert());
        let mut start = cursor;
        start.set_line_offset(0);
        let mut end = cursor;
        if !end.ends_line() {
            end.forward_to_line_end();
        }
        let before = buffer.text(&start, &cursor, true);
        let after = buffer.text(&cursor, &end, true);
        let Some(action) = lists::on_enter(&before, &after) else {
            return false;
        };
        buffer.begin_user_action();
        match action {
            Enter::Continue(marker) => buffer.insert(&mut cursor, &format!("\n{marker}")),
            Enter::End(_) => buffer.delete(&mut start, &mut cursor),
        }
        buffer.end_user_action();
        self.view.scroll_mark_onscreen(&buffer.get_insert());
        true
    }

    pub fn node(&self) -> Option<i64> {
        self.node.get()
    }

    pub fn buffer(&self) -> Option<sourceview5::Buffer> {
        self.view.buffer().downcast().ok()
    }

    /// `node` is None for the empty buffer shown when nothing is selected.
    fn new_buffer(&self, text: &str, node: Option<i64>) -> sourceview5::Buffer {
        let buffer = sourceview5::Buffer::new(None);
        buffer.set_highlight_syntax(false);
        buffer.set_highlight_matching_brackets(false);
        buffer.set_style_scheme(self.scheme.borrow().as_ref());
        buffer.begin_irreversible_action();
        buffer.set_text(text);
        buffer.end_irreversible_action();
        buffer.place_cursor(&buffer.start_iter());
        buffer.set_modified(false);

        let app = self.app.clone();
        let unsynced = self.unsynced.clone();
        buffer.connect_changed(move |_| {
            unsynced.borrow_mut().extend(node);
            if let Some(app) = app.borrow().upgrade() {
                app.changed();
                app.find.text_changed(&app);
            }
        });
        let app = self.app.clone();
        buffer.connect_modified_changed(move |_| {
            if let Some(app) = app.borrow().upgrade() {
                // The signal can fire while the document is borrowed.
                glib::idle_add_local_once(move || app.update_title());
            }
        });
        let app = self.app.clone();
        buffer.connect_cursor_position_notify(move |_| {
            if let Some(app) = app.borrow().upgrade() {
                glib::idle_add_local_once(move || app.update_position());
            }
        });
        buffer
    }

    /// Drops all buffers, for example when another document opens.
    pub fn reset(&self) {
        self.buffers.borrow_mut().clear();
        self.unsynced.borrow_mut().clear();
        self.shown.borrow_mut().clear();
        self.cursors.borrow_mut().clear();
        self.show_nothing();
    }

    /// An empty, read only view.
    fn show_nothing(&self) {
        self.node.set(None);
        self.view.set_buffer(Some(&self.new_buffer("", None)));
        self.view.set_editable(false);
    }

    pub fn show(&self, doc: &mut Doc, node: Option<i64>) -> Result<(), Error> {
        let Some(node) = node.filter(|&n| doc.exists(n)) else {
            self.show_nothing();
            return Ok(());
        };
        let existing = self.buffers.borrow().get(&node).cloned();
        let buffer = match existing {
            Some(b) => b,
            None => {
                let text = match doc.body(node) {
                    Ok(text) => text,
                    Err(e) => {
                        // Not the previous note's text under this one's name.
                        self.show_nothing();
                        return Err(e);
                    }
                };
                let b = self.new_buffer(text, Some(node));
                if let Some(offset) = self.cursors.borrow_mut().remove(&node) {
                    b.place_cursor(&b.iter_at_offset(offset));
                }
                self.buffers.borrow_mut().insert(node, b.clone());
                b
            }
        };
        self.forget_old(doc, node);
        self.node.set(Some(node));
        if self.view.buffer() != buffer {
            self.view.set_buffer(Some(&buffer));
            self.view
                .scroll_to_mark(&buffer.get_insert(), 0.1, false, 0.0, 0.0);
        }
        self.lists_apply
            .set(doc.get(node).is_some_and(|p| p.kind != Kind::Json));
        let read_only = doc.get(node).is_some_and(|p| p.read_only);
        self.view.set_editable(!read_only);
        Ok(())
    }

    /// Notes `current` as shown, and drops the buffers of the notes shown
    /// longest ago, beyond `MAX_BUFFERS`, together with the document's copy
    /// of their text. Buffers with changes are kept.
    fn forget_old(&self, doc: &mut Doc, current: i64) {
        let mut shown = self.shown.borrow_mut();
        shown.retain(|&id| id != current);
        shown.push_back(current);
        let mut buffers = self.buffers.borrow_mut();
        let mut excess = buffers.len().saturating_sub(MAX_BUFFERS + 1);
        if excess == 0 {
            return;
        }
        let unsynced = self.unsynced.borrow();
        shown.retain(|&id| {
            if excess == 0 || id == current {
                return true;
            }
            let Some(buffer) = buffers.get(&id) else {
                return false;
            };
            if buffer.is_modified() || unsynced.contains(&id) {
                return true;
            }
            let cursor = buffer.iter_at_mark(&buffer.get_insert()).offset();
            self.cursors.borrow_mut().insert(id, cursor);
            buffers.remove(&id);
            doc.unload(id);
            excess -= 1;
            false
        });
    }

    pub fn is_modified(&self) -> bool {
        self.buffers.borrow().values().any(|b| b.is_modified())
    }

    /// Writes edited buffers into the document. They stay marked modified
    /// until saved, so call `set_saved` after a successful save.
    pub fn sync(&self, doc: &mut Doc) {
        // Forget buffers of nodes removed for good. Trashed ones keep theirs.
        self.buffers
            .borrow_mut()
            .retain(|&id, _| doc.get(id).is_some());
        let buffers = self.buffers.borrow();
        for id in self.unsynced.borrow_mut().drain() {
            if let Some(buffer) = buffers.get(&id) {
                doc.set_body(id, text_of(buffer));
            }
        }
    }

    pub fn set_saved(&self) {
        for buffer in self.buffers.borrow().values() {
            buffer.set_modified(false);
        }
    }

    /// Cursor line and column, from 1.
    pub fn position(&self) -> (i32, i32) {
        let buffer = self.view.buffer();
        let iter = buffer.iter_at_mark(&buffer.get_insert());
        (iter.line() + 1, iter.line_offset() + 1)
    }

    /// Selects a range given in characters and scrolls to it.
    pub fn select(&self, start: usize, end: usize) {
        let buffer = self.view.buffer();
        let (a, b) = (
            buffer.iter_at_offset(start as i32),
            buffer.iter_at_offset(end as i32),
        );
        buffer.select_range(&a, &b);
        self.view
            .scroll_to_mark(&buffer.get_insert(), 0.1, false, 0.0, 0.0);
    }

    pub fn undo(&self) {
        if self.view.is_editable() {
            self.view.buffer().undo();
            self.view
                .scroll_mark_onscreen(&self.view.buffer().get_insert());
        }
    }

    pub fn redo(&self) {
        if self.view.is_editable() {
            self.view.buffer().redo();
            self.view
                .scroll_mark_onscreen(&self.view.buffer().get_insert());
        }
    }

    /// Start of the first and end of the last selected line.
    fn selected_lines(&self) -> (gtk::TextIter, gtk::TextIter) {
        let buffer = self.view.buffer();
        let (mut start, mut end) = buffer.selection_bounds().unwrap_or_else(|| {
            let i = buffer.iter_at_mark(&buffer.get_insert());
            (i, i)
        });
        // A selection that ends at a line start does not include that line.
        if end.line() > start.line() && end.starts_line() {
            end.backward_char();
        }
        start.set_line_offset(0);
        if !end.ends_line() {
            end.forward_to_line_end();
        }
        (start, end)
    }

    pub fn delete_line(&self) {
        if !self.view.is_editable() {
            return;
        }
        let buffer = self.view.buffer();
        let (mut start, mut end) = self.selected_lines();
        buffer.begin_user_action();
        // Take the newline after the block, or the one before the last line.
        if !end.forward_char() {
            start.backward_char();
        }
        buffer.delete(&mut start, &mut end);
        buffer.end_user_action();
    }

    pub fn duplicate_line(&self) {
        if !self.view.is_editable() {
            return;
        }
        let buffer = self.view.buffer();
        let (start, mut end) = self.selected_lines();
        let copy = format!("\n{}", buffer.text(&start, &end, true));
        buffer.begin_user_action();
        buffer.insert(&mut end, &copy);
        buffer.end_user_action();
    }

    pub fn move_line(&self, down: bool) {
        if self.view.is_editable() {
            self.view.emit_by_name::<()>("move-lines", &[&down]);
        }
    }
}

pub fn connect(app: &Rc<App>) {
    app.editor.app.replace(Rc::downgrade(app));
    let weak = Rc::downgrade(app);
    app.editor.view.connect_preedit_changed(move |_, text| {
        if let Some(app) = weak.upgrade() {
            app.editor.composing.set(!text.is_empty());
        }
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(app);
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
        let held = gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SHIFT_MASK;
        match weak.upgrade() {
            Some(app) if enter && !modifiers.intersects(held) && app.editor.enter_in_list() => {
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    app.editor.view.add_controller(keys);
    app.editor.reset();
}
