//! Find and replace bar, with the result list of the all-node search.

use super::{App, dialogs, gtk};
use cherrust::core::search::{self, Options};
use gtk::{gdk, glib, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

const MAX_HITS: usize = 500;
/// Matches marked in the shown note, at most.
const MAX_MARKS: usize = 10_000;
const MARK_TAG: &str = "find-match";
const BAD_REGEX: &str = "Bad regular expression";

pub struct Find {
    pub root: gtk::Box,
    entry: gtk::Entry,
    replace_entry: gtk::Entry,
    replace_row: gtk::Box,
    case: gtk::CheckButton,
    word: gtk::CheckButton,
    regex: gtk::CheckButton,
    message: gtk::Label,
    buttons: [gtk::Button; 6],
    results: gtk::StringList,
    results_view: gtk::ListView,
    results_scroll: gtk::ScrolledWindow,
    selection: gtk::SingleSelection,
    hits: RefCell<Vec<search::Hit>>,
    /// The buffer whose matches are marked. Marks come from the same regex
    /// engine as the search itself, so they always agree with it.
    marked: RefCell<Option<gtk::TextBuffer>>,
    /// Background of the marks.
    color: RefCell<String>,
    /// Pending refresh of the marks after the text changed.
    pending: RefCell<Option<glib::SourceId>>,
}

/// For byte ranges of `text`: (byte start, char start, char end), computed
/// in one pass. Text buffers count in characters.
fn char_spans(text: &str, found: &[(usize, usize)]) -> Vec<(usize, usize, usize)> {
    let (mut byte, mut chars) = (0, 0);
    found
        .iter()
        .map(|&(s, e)| {
            chars += text[byte..s].chars().count();
            byte = s;
            (s, chars, chars + text[s..e].chars().count())
        })
        .collect()
}

fn unmark(buffer: &gtk::TextBuffer) {
    if let Some(tag) = buffer.tag_table().lookup(MARK_TAG) {
        let (a, b) = buffer.bounds();
        buffer.remove_tag(&tag, &a, &b);
    }
}

fn row(widgets: &[&gtk::Widget]) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    for w in widgets {
        row.append(*w);
    }
    row
}

impl Find {
    pub fn new() -> Find {
        let entry = gtk::Entry::builder()
            .placeholder_text("Find")
            .hexpand(true)
            .build();
        let replace_entry = gtk::Entry::builder()
            .placeholder_text("Replace with")
            .hexpand(true)
            .build();
        let case = gtk::CheckButton::with_label("Case");
        let word = gtk::CheckButton::with_label("Word");
        let regex = gtk::CheckButton::with_label("Regex");
        let message = gtk::Label::new(None);
        let button = |label: &str| gtk::Button::with_label(label);
        let buttons = [
            button("Previous"),
            button("Next"),
            button("All nodes"),
            button("✕"),
            button("Replace"),
            button("Replace all"),
        ];
        let [prev, next, all, close, one, every] = &buttons;
        let find_row = row(&[
            entry.upcast_ref(),
            case.upcast_ref(),
            word.upcast_ref(),
            regex.upcast_ref(),
            prev.upcast_ref(),
            next.upcast_ref(),
            all.upcast_ref(),
            message.upcast_ref(),
            close.upcast_ref(),
        ]);
        let replace_row = row(&[
            replace_entry.upcast_ref(),
            one.upcast_ref(),
            every.upcast_ref(),
        ]);

        let results = gtk::StringList::new(&[]);
        let selection = gtk::SingleSelection::builder()
            .model(&results)
            .autoselect(false)
            .can_unselect(true)
            .build();
        let factory = dialogs::line_factory(gtk::pango::EllipsizeMode::End);
        let results_view = gtk::ListView::new(Some(selection.clone()), Some(factory));
        results_view.set_single_click_activate(true);
        let results_scroll = gtk::ScrolledWindow::builder()
            .child(&results_view)
            .height_request(180)
            .visible(false)
            .build();

        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.add_css_class("findbar");
        root.append(&find_row);
        root.append(&replace_row);
        root.append(&results_scroll);
        root.set_visible(false);
        Find {
            root,
            entry,
            replace_entry,
            replace_row,
            case,
            word,
            regex,
            message,
            buttons,
            results,
            results_view,
            results_scroll,
            selection,
            hits: Default::default(),
            marked: Default::default(),
            color: RefCell::new("#808080".into()),
            pending: Default::default(),
        }
    }

    pub fn open(&self, app: &Rc<App>, replace: bool) {
        let buffer = app.editor.view.buffer();
        if let Some((a, b)) = buffer.selection_bounds() {
            let text = buffer.text(&a, &b, true);
            if !text.contains('\n') {
                self.entry.set_text(&text);
            }
        }
        self.root.set_visible(true);
        self.replace_row.set_visible(replace);
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
        self.highlight(app);
    }

    pub fn open_all(&self, app: &Rc<App>) {
        self.open(app, false);
        if !self.entry.text().is_empty() {
            self.all(app);
        }
    }

    pub fn close(&self, app: &Rc<App>) {
        self.root.set_visible(false);
        self.highlight(app);
        app.editor.view.grab_focus();
    }

    /// Sets the background of marked matches.
    pub fn set_color(&self, app: &App, color: &str) {
        self.color.replace(color.into());
        self.highlight(app);
    }

    /// Marks every match in the shown note while the find bar is open.
    fn highlight(&self, app: &App) {
        if let Some(source) = self.pending.take() {
            source.remove();
        }
        if let Some(old) = self.marked.take() {
            unmark(&old);
        }
        if self.message.text() == BAD_REGEX {
            self.message.set_text("");
        }
        if !self.root.is_visible() {
            return;
        }
        let Some((text, found, _)) = self.matches(app) else {
            return;
        };
        let buffer = app.editor.view.buffer();
        let table = buffer.tag_table();
        let tag = table.lookup(MARK_TAG).unwrap_or_else(|| {
            let tag = gtk::TextTag::new(Some(MARK_TAG));
            table.add(&tag);
            tag
        });
        tag.set_background(Some(&self.color.borrow()));
        for (_, a, b) in char_spans(&text, &found).into_iter().take(MAX_MARKS) {
            buffer.apply_tag(
                &tag,
                &buffer.iter_at_offset(a as i32),
                &buffer.iter_at_offset(b as i32),
            );
        }
        self.marked.replace(Some(buffer));
    }

    /// Refreshes the marks shortly after the text changed.
    pub fn text_changed(&self, app: &Rc<App>) {
        if !self.root.is_visible() || self.pending.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(app);
        let source = glib::timeout_add_local_once(Duration::from_millis(200), move || {
            if let Some(app) = weak.upgrade() {
                // This source is finished: forget it before `highlight` removes pending ones.
                app.find.pending.take();
                app.find.highlight(&app);
            }
        });
        self.pending.replace(Some(source));
    }

    pub fn clear_results(&self) {
        self.hits.borrow_mut().clear();
        self.results.splice(0, self.results.n_items(), &[]);
        self.results_scroll.set_visible(false);
        self.message.set_text("");
    }

    fn options(&self) -> Options {
        Options {
            case_sensitive: self.case.is_active(),
            whole_word: self.word.is_active(),
            regex: self.regex.is_active(),
        }
    }

    fn pattern(&self) -> Option<regex::Regex> {
        let query = self.entry.text();
        if query.is_empty() {
            return None;
        }
        match search::build(&query, self.options()) {
            Ok(re) => Some(re),
            Err(_) => {
                self.message.set_text(BAD_REGEX);
                None
            }
        }
    }

    /// Matches in the current buffer, as byte ranges of its text.
    fn matches(&self, app: &App) -> Option<(String, Vec<(usize, usize)>, regex::Regex)> {
        let re = self.pattern()?;
        let buffer = app.editor.view.buffer();
        let (a, b) = buffer.bounds();
        let text: String = buffer.text(&a, &b, true).into();
        let found = re
            .find_iter(&text)
            .filter(|m| !m.is_empty())
            .map(|m| (m.start(), m.end()))
            .collect();
        Some((text, found, re))
    }

    /// Selects the next or previous match, wrapping around.
    pub fn step(&self, app: &Rc<App>, forward: bool) {
        if self.entry.text().is_empty() {
            return self.open(app, false);
        }
        let Some((text, found, _)) = self.matches(app) else {
            return;
        };
        if found.is_empty() {
            self.message.set_text("Not found");
            return;
        }
        let buffer = app.editor.view.buffer();
        let (a, b) = buffer.selection_bounds().unwrap_or_else(|| {
            let i = buffer.iter_at_mark(&buffer.get_insert());
            (i, i)
        });
        let byte = |chars: i32| {
            text.char_indices()
                .nth(chars as usize)
                .map_or(text.len(), |(i, _)| i)
        };
        let index = if forward {
            let from = byte(b.offset());
            found.iter().position(|&(s, _)| s >= from).unwrap_or(0)
        } else {
            let to = byte(a.offset());
            found
                .iter()
                .rposition(|&(_, e)| e <= to)
                .unwrap_or(found.len() - 1)
        };
        let (s, e) = found[index];
        let start = text[..s].chars().count();
        app.editor.select(start, start + text[s..e].chars().count());
        self.message
            .set_text(&format!("{} of {}", index + 1, found.len()));
    }

    /// The text that replaces the match starting at byte `at`.
    fn replacement(&self, re: &regex::Regex, text: &str, at: usize) -> String {
        let with = self.replace_entry.text();
        match re.captures_at(text, at) {
            Some(c) if self.regex.is_active() => {
                let mut out = String::new();
                c.expand(&with, &mut out);
                out
            }
            _ => with.into(),
        }
    }

    fn replace(&self, app: &Rc<App>, all: bool) {
        if !app.editor.view.is_editable() {
            self.message.set_text("Read only");
            return;
        }
        let Some((text, found, re)) = self.matches(app) else {
            return;
        };
        let buffer = app.editor.view.buffer();
        let selected = buffer
            .selection_bounds()
            .map(|(a, b)| (a.offset() as usize, b.offset() as usize));
        let spans = char_spans(&text, &found);
        let targets: Vec<_> = spans
            .iter()
            .filter(|&&(_, a, b)| all || selected == Some((a, b)))
            .collect();
        if targets.is_empty() {
            return self.step(app, true);
        }
        buffer.begin_user_action();
        // From the end, so that earlier offsets stay valid.
        for &&(at, a, b) in targets.iter().rev() {
            let with = self.replacement(&re, &text, at);
            let (mut a, mut b) = (
                buffer.iter_at_offset(a as i32),
                buffer.iter_at_offset(b as i32),
            );
            buffer.delete(&mut a, &mut b);
            buffer.insert(&mut a, &with);
        }
        buffer.end_user_action();
        if all {
            self.message
                .set_text(&format!("Replaced {}", targets.len()));
        } else {
            self.step(app, true);
        }
    }

    fn all(&self, app: &Rc<App>) {
        let Some(re) = self.pattern() else { return };
        app.sync();
        let (hits, lines) = {
            let doc = app.doc.borrow();
            let Some(doc) = doc.as_ref() else { return };
            let hits = match search::all_nodes(doc, &re, MAX_HITS) {
                Ok(h) => h,
                Err(e) => return app.error("Search failed", e),
            };
            let lines: Vec<String> = hits
                .iter()
                .map(|h| {
                    let line = if h.line == 0 {
                        String::new()
                    } else {
                        format!(":{}", h.line)
                    };
                    format!("{}{line}   {}", doc.breadcrumb(h.node), h.snippet.trim())
                })
                .collect();
            (hits, lines)
        };
        let more = if hits.len() >= MAX_HITS { "+" } else { "" };
        self.message
            .set_text(&format!("{}{more} found", hits.len()));
        self.hits.replace(hits);
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        self.results.splice(0, self.results.n_items(), &lines);
        self.selection.set_selected(gtk::INVALID_LIST_POSITION);
        self.results_scroll.set_visible(!lines.is_empty());
    }

    fn open_hit(&self, app: &Rc<App>, index: usize) {
        let Some((node, line, start, end)) = self
            .hits
            .borrow()
            .get(index)
            .map(|h| (h.node, h.line, h.start, h.end))
        else {
            return;
        };
        if !app.doc.borrow().as_ref().is_some_and(|d| d.exists(node)) {
            return;
        }
        app.tree.select(app, node);
        if line == 0 {
            // A name or tag match: there is nothing to select in the text.
            app.tree.focus();
            return;
        }
        // The view needs a layout pass before it can scroll.
        let app = app.clone();
        glib::idle_add_local_once(move || {
            app.editor.select(start, end);
            app.editor.view.grab_focus();
        });
    }
}

pub fn connect(app: &Rc<App>) {
    let find = &app.find;
    let on = |button: &gtk::Button, run: fn(&Rc<App>)| {
        let app = app.clone();
        button.connect_clicked(move |_| run(&app));
    };
    let [prev, next, all, close, one, every] = &find.buttons;
    on(prev, |a| a.find.step(a, false));
    on(next, |a| a.find.step(a, true));
    on(all, |a| a.find.all(a));
    on(close, |a| a.find.close(a));
    on(one, |a| a.find.replace(a, false));
    on(every, |a| a.find.replace(a, true));

    let a = app.clone();
    find.entry.connect_changed(move |_| a.find.highlight(&a));
    for option in [&find.case, &find.word, &find.regex] {
        let a = app.clone();
        option.connect_toggled(move |_| a.find.highlight(&a));
    }
    // Another note was opened.
    let a = app.clone();
    app.editor
        .view
        .connect_buffer_notify(move |_| a.find.highlight(&a));

    let a = app.clone();
    find.entry.connect_activate(move |_| a.find.step(&a, true));
    let a = app.clone();
    find.replace_entry
        .connect_activate(move |_| a.find.replace(&a, false));
    let a = app.clone();
    find.results_view
        .connect_activate(move |_, i| a.find.open_hit(&a, i as usize));

    let keys = gtk::EventControllerKey::new();
    let a = app.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            a.find.close(&a);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    find.root.add_controller(keys);
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Replaces every match, as the button does.
    pub fn replace_all(app: &Rc<App>, find: &str, with: &str, regex: bool) {
        app.find.regex.set_active(regex);
        app.find.open(app, true);
        app.find.entry.set_text(find);
        app.find.replace_entry.set_text(with);
        app.find.replace(app, true);
    }

    #[test]
    fn spans_count_characters() {
        // "ż" has two bytes, "€" three.
        assert_eq!(
            char_spans("żab€ab", &[(2, 4), (7, 9)]),
            [(2, 1, 3), (7, 4, 6)]
        );
    }
}
