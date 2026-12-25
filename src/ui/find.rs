//! Find and replace bar, with the result list of the all-node search.

use super::App;
use super::edit::char_of;
use cherrust::core::search::{self, Hit, Options};
use eframe::egui::{
    Align, Button, Context, Id, Key, Layout, Modifiers, ScrollArea, TextEdit, Ui, vec2,
};
use regex::Regex;
use std::ops::Range;

const MAX_HITS: usize = 500;
/// Matches marked in the shown note, at most.
const MAX_MARKS: usize = 10_000;
const BAD_REGEX: &str = "Bad regular expression";

#[derive(Default)]
pub struct Find {
    pub visible: bool,
    replacing: bool,
    query: String,
    with: String,
    case: bool,
    word: bool,
    regex: bool,
    message: String,
    hits: Vec<(Hit, String)>,
    focus: bool,
    /// Matches in the shown note, and what they were made from.
    marks: Vec<Range<usize>>,
    marked: Option<(u64, String, [bool; 3])>,
}

fn entry_id() -> Id {
    Id::unique("find-entry")
}

fn replace_id() -> Id {
    Id::unique("replace-entry")
}

impl Find {
    pub fn clear_results(&mut self) {
        self.hits.clear();
        self.message.clear();
    }

    fn pattern(&mut self) -> Option<Regex> {
        if self.query.is_empty() {
            return None;
        }
        let options = Options {
            case_sensitive: self.case,
            whole_word: self.word,
            regex: self.regex,
        };
        match search::build(&self.query, options) {
            Ok(re) => {
                if self.message == BAD_REGEX {
                    self.message.clear();
                }
                Some(re)
            }
            Err(_) => {
                self.message = BAD_REGEX.into();
                None
            }
        }
    }

    /// Byte ranges to mark in the shown note, while the bar is open.
    pub fn marks(&mut self, text: &str, revision: u64) -> Vec<Range<usize>> {
        if !self.visible {
            self.marked = None;
            return Vec::new();
        }
        let key = (
            revision,
            self.query.clone(),
            [self.case, self.word, self.regex],
        );
        if self.marked.as_ref() != Some(&key) {
            self.marked = Some(key);
            self.marks = match self.pattern() {
                Some(re) => found(&re, text).take(MAX_MARKS).collect(),
                None => Vec::new(),
            };
        }
        self.marks.clone()
    }
}

fn found<'a>(re: &'a Regex, text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
    re.find_iter(text)
        .filter(|m| !m.is_empty())
        .map(|m| m.range())
}

/// The text that replaces the match starting at byte `at`.
fn replacement(re: &Regex, text: &str, at: usize, with: &str, expand: bool) -> String {
    match re.captures_at(text, at) {
        Some(c) if expand => {
            let mut out = String::new();
            c.expand(with, &mut out);
            out
        }
        _ => with.into(),
    }
}

pub fn open(app: &mut App, ctx: &Context, replace: bool) {
    let selection = app.editor.selection(ctx);
    let text: String = app
        .editor
        .text()
        .chars()
        .skip(selection.start)
        .take(selection.len())
        .collect();
    if !text.is_empty() && !text.contains('\n') {
        app.find.query = text;
    }
    app.find.visible = true;
    app.find.replacing = replace;
    app.find.focus = true;
}

pub fn open_all(app: &mut App, ctx: &Context) {
    open(app, ctx, false);
    if !app.find.query.is_empty() {
        all(app);
    }
}

pub fn close(app: &mut App) {
    app.find.visible = false;
    app.editor.focus = true;
}

/// Selects the next or previous match, wrapping around.
pub fn step(app: &mut App, ctx: &Context, forward: bool) {
    if app.find.query.is_empty() {
        return open(app, ctx, false);
    }
    let Some(re) = app.find.pattern() else { return };
    let text = app.editor.text();
    let all: Vec<_> = found(&re, text).collect();
    if all.is_empty() {
        app.find.message = "Not found".into();
        return;
    }
    let selection = app.editor.selection(ctx);
    let index = if forward {
        let from = super::edit::byte_of(text, selection.end);
        all.iter().position(|m| m.start >= from).unwrap_or(0)
    } else {
        let to = super::edit::byte_of(text, selection.start);
        all.iter()
            .rposition(|m| m.end <= to)
            .unwrap_or(all.len() - 1)
    };
    let m = &all[index];
    let chars = char_of(text, m.start)..char_of(text, m.end);
    app.find.message = format!("{} of {}", index + 1, all.len());
    app.editor.select(ctx, chars);
}

fn replace(app: &mut App, ctx: &Context, every: bool) {
    if app.editor.read_only {
        app.find.message = "Read only".into();
        return;
    }
    let Some(re) = app.find.pattern() else { return };
    let text = app.editor.text();
    let selection = app.editor.selection(ctx);
    let selected =
        super::edit::byte_of(text, selection.start)..super::edit::byte_of(text, selection.end);
    let targets: Vec<_> = found(&re, text)
        .filter(|m| every || *m == selected)
        .collect();
    if targets.is_empty() {
        return step(app, ctx, true);
    }
    let (mut out, mut at) = (String::with_capacity(text.len()), 0);
    for m in &targets {
        out.push_str(&text[at..m.start]);
        out.push_str(&replacement(
            &re,
            text,
            m.start,
            &app.find.with,
            app.find.regex,
        ));
        at = m.end;
    }
    let cursor = out.chars().count();
    out.push_str(&text[at..]);
    app.editor.replace_text(ctx, out, cursor..cursor);
    app.changed();
    if every {
        app.find.message = format!("Replaced {}", targets.len());
    } else {
        step(app, ctx, true);
    }
}

fn all(app: &mut App) {
    let Some(re) = app.find.pattern() else { return };
    app.sync();
    let Some(doc) = app.doc.as_ref() else { return };
    let hits = match search::all_nodes(doc, &re, MAX_HITS) {
        Ok(h) => h,
        Err(e) => return app.error("Search failed", e),
    };
    let more = if hits.len() >= MAX_HITS { "+" } else { "" };
    app.find.message = format!("{}{more} found", hits.len());
    app.find.hits = hits
        .into_iter()
        .map(|h| {
            let line = if h.line == 0 {
                String::new()
            } else {
                format!(":{}", h.line)
            };
            let name = doc.breadcrumb(h.node);
            let text = format!("{name}{line}   {}", h.snippet.trim());
            (h, text)
        })
        .collect();
}

fn open_hit(app: &mut App, ctx: &Context, index: usize) {
    let Some((hit, _)) = app.find.hits.get(index) else {
        return;
    };
    let (node, line, range) = (hit.node, hit.line, hit.start..hit.end);
    if !app.doc.as_ref().is_some_and(|d| d.exists(node)) {
        return;
    }
    app.select(node);
    if line == 0 {
        // A name or tag match: there is nothing to select in the text.
        app.tree.focus = true;
    } else {
        app.editor.select(ctx, range);
        app.editor.focus = true;
    }
}

/// One row, filled from the right so that the entry gets what is left.
fn bar_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y + 4.0);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), add);
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let f = &mut app.find;
    let enter = |ui: &Ui| ui.input(|i| i.key_pressed(Key::Enter));
    let (mut next, mut previous, mut search_all, mut shut) = (false, false, false, false);
    ui.add_space(4.0);
    // The rows are laid out from the right, so without this Tab would go to
    // "Replace all".
    if f.replacing
        && ctx.memory(|m| m.has_focus(entry_id()))
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab))
    {
        ctx.memory_mut(|m| m.request_focus(replace_id()));
    }
    bar_row(ui, |ui| {
        shut = ui.button("✖").clicked();
        ui.label(&f.message);
        search_all = ui.button("All nodes").clicked();
        next = ui.button("Next").clicked();
        previous = ui.button("Previous").clicked();
        ui.checkbox(&mut f.regex, "Regex");
        ui.checkbox(&mut f.word, "Word");
        ui.checkbox(&mut f.case, "Case");
        let field = TextEdit::singleline(&mut f.query)
            .id(entry_id())
            .lock_focus(f.replacing)
            .hint_text("Find")
            .desired_width(f32::INFINITY)
            .show(ui);
        if std::mem::take(&mut f.focus) {
            field.response.request_focus();
            let mut state = field.state;
            let everything = eframe::egui::text::CCursorRange::select_all_str(&f.query);
            state.cursor.set_char_range(Some(everything));
            state.store(ui.ctx(), entry_id());
        }
        if field.response.lost_focus() && enter(ui) {
            next = true;
            field.response.request_focus();
        }
    });
    let (mut one, mut every) = (false, false);
    if f.replacing {
        bar_row(ui, |ui| {
            every = ui.button("Replace all").clicked();
            one = ui.button("Replace").clicked();
            let field = TextEdit::singleline(&mut f.with)
                .id(replace_id())
                .hint_text("Replace with")
                .desired_width(f32::INFINITY);
            let field = ui.add(field);
            if field.lost_focus() && enter(ui) {
                one = true;
                field.request_focus();
            }
        });
    }
    let mut clicked = None;
    if !f.hits.is_empty() {
        let height = ui.text_style_height(&eframe::egui::TextStyle::Body) + 4.0;
        ScrollArea::vertical()
            .id_salt("hits")
            .max_height(180.0)
            .min_scrolled_height(180.0)
            .auto_shrink(false)
            .show_rows(ui, height, f.hits.len(), |ui, range| {
                for i in range {
                    let size = vec2(ui.available_width(), height);
                    let row = ui.add_sized(
                        size,
                        Button::new(f.hits[i].1.as_str())
                            .frame_when_inactive(false)
                            .truncate()
                            .right_text(""),
                    );
                    if row.clicked() {
                        clicked = Some(i);
                    }
                }
            });
    }
    ui.add_space(4.0);
    if shut {
        close(app);
    } else if next || previous {
        step(app, &ctx, next);
    } else if search_all {
        all(app);
    } else if one || every {
        replace(app, &ctx, every);
    } else if let Some(i) = clicked {
        open_hit(app, &ctx, i);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Replaces every match in the shown note.
    pub fn replace_all(app: &mut App, query: &str, with: &str, regex: bool) {
        app.find.query = query.into();
        app.find.with = with.into();
        app.find.regex = regex;
        let ctx = app.ctx.clone();
        replace(app, &ctx, true);
    }

    #[test]
    fn replacements_expand_groups_only_for_regex() {
        let re = Regex::new("(a)b").unwrap();
        assert_eq!(replacement(&re, "xab", 1, "$1$1", true), "aa");
        assert_eq!(replacement(&re, "xab", 1, "$1$1", false), "$1$1");
    }
}
