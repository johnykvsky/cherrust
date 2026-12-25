//! The text editor. Each node keeps its own text and undo history.

use super::edit::{self, Edited};
use super::theme::{self, Colors};
use cherrust::core::config::Settings;
use cherrust::core::doc::{Doc, Error, Kind};
use eframe::egui::text::{CCursor, CCursorRange, LayoutJob, LayoutSection, TextFormat};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::util::undoer::{self, Undoer};
use eframe::egui::{
    self, Align, Align2, Color32, Context, Event, Frame, Id, Key, Margin, Rect, ScrollArea, Shape,
    TextBuffer, TextEdit, Ui, UiBuilder, pos2, vec2,
};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;

/// Texts kept for notes not shown. Beyond this, the least recently shown ones
/// without unsaved changes are dropped, with their undo history.
const MAX_BUFFERS: usize = 50;
/// Each step of the undo history is a copy of the text. This many are kept, but
/// fewer for a long text, so that they stay within `UNDO_BYTES`.
const MAX_UNDOS: usize = 100;
const MIN_UNDOS: usize = 10;
const UNDO_BYTES: usize = 20_000_000;
/// What the histories of all kept texts may take together. Beyond this, texts
/// are dropped as with `MAX_BUFFERS`.
const ALL_UNDO_BYTES: usize = 100_000_000;
const MARGIN: f32 = 6.0;

struct Buffer {
    text: String,
    modified: bool,
    /// The most undo steps its history keeps now.
    undos: usize,
}

impl Buffer {
    /// The most that the text and its history can take.
    fn weight(&self) -> usize {
        self.text.len() * self.undos
    }
}

#[derive(Default)]
pub struct Editor {
    buffers: HashMap<i64, Buffer>,
    /// Nodes in the order they were last shown, oldest first.
    shown: VecDeque<i64>,
    node: Option<i64>,
    /// Nodes edited since the last `sync`.
    unsynced: HashSet<i64>,
    /// Changes with each document, so that ids of notes are not mixed up.
    document: u64,
    /// Changes with every edit and shown note.
    pub revision: u64,
    pub read_only: bool,
    /// False for JSON nodes.
    lists_apply: bool,
    /// Scroll to the cursor in the next frame.
    reveal: bool,
    /// Take the focus as soon as no dialog is open.
    pub focus: bool,
    /// Cursor line and column, from 1.
    pub position: (usize, usize),
}

impl Editor {
    fn id_of(&self, node: i64) -> Id {
        Id::unique(("editor", self.document, node))
    }

    pub fn node(&self) -> Option<i64> {
        self.node
    }

    pub fn text(&self) -> &str {
        self.node
            .and_then(|n| self.buffers.get(&n))
            .map_or("", |b| &b.text)
    }

    pub fn has_focus(&self, ctx: &Context) -> bool {
        self.node
            .is_some_and(|n| ctx.memory(|m| m.has_focus(self.id_of(n))))
    }

    /// Drops all texts, for example when another document opens.
    pub fn reset(&mut self, ctx: &Context) {
        for &node in self.buffers.keys() {
            let id = self.id_of(node);
            ctx.data_mut(|d| d.remove::<TextEditState>(id));
        }
        *self = Editor {
            document: self.document + 1,
            revision: self.revision + 1,
            ..Default::default()
        };
    }

    pub fn show_node(
        &mut self,
        ctx: &Context,
        doc: &mut Doc,
        node: Option<i64>,
    ) -> Result<(), Error> {
        self.revision += 1;
        self.position = (1, 1);
        let before = self.node.take();
        let Some(node) = node.filter(|&n| doc.exists(n)) else {
            return Ok(());
        };
        if let Entry::Vacant(entry) = self.buffers.entry(node) {
            entry.insert(Buffer {
                text: doc.body(node)?.to_string(),
                modified: false,
                undos: MAX_UNDOS,
            });
        }
        self.node = Some(node);
        self.limit_undo(ctx);
        self.forget_old(ctx, doc, node);
        self.reveal = before != Some(node);
        let props = doc.get(node);
        self.lists_apply = props.is_some_and(|p| p.kind != Kind::Json);
        self.read_only = props.is_some_and(|p| p.read_only);
        Ok(())
    }

    fn forget_old(&mut self, ctx: &Context, doc: &mut Doc, current: i64) {
        self.shown.retain(|&id| id != current);
        self.shown.push_back(current);
        let mut excess = self.buffers.len().saturating_sub(MAX_BUFFERS + 1);
        let mut weight: usize = self.buffers.values().map(Buffer::weight).sum();
        let document = self.document;
        let (buffers, unsynced) = (&mut self.buffers, &self.unsynced);
        self.shown.retain(|&id| {
            if (excess == 0 && weight <= ALL_UNDO_BYTES) || id == current {
                return true;
            }
            match buffers.get(&id) {
                None => return false,
                Some(b) if b.modified || unsynced.contains(&id) => return true,
                Some(b) => weight -= b.weight(),
            }
            buffers.remove(&id);
            doc.unload(id);
            // The state also has the cursor: keep that.
            let state_id = Id::unique(("editor", document, id));
            if let Some(mut state) = TextEditState::load(ctx, state_id) {
                state.clear_undoer();
                state.store(ctx, state_id);
            }
            excess = excess.saturating_sub(1);
            false
        });
    }

    /// Keeps fewer undo steps when the shown text has become long.
    fn limit_undo(&mut self, ctx: &Context) {
        let Some(node) = self.node else { return };
        let id = self.id_of(node);
        let Some(buffer) = self.buffers.get_mut(&node) else {
            return;
        };
        let wanted = (UNDO_BYTES / buffer.text.len().max(1)).clamp(MIN_UNDOS, MAX_UNDOS);
        // Not at every letter: moving the steps over takes a moment.
        if wanted >= buffer.undos || (wanted > MIN_UNDOS && wanted > buffer.undos * 3 / 4) {
            return;
        }
        buffer.undos = wanted;
        let mut state = TextEditState::load(ctx, id).unwrap_or_default();
        let range = state.cursor.char_range().unwrap_or_default();
        let old = state.undoer();
        // The old steps go before the new ones are kept.
        state.clear_undoer();
        let current = (range, buffer.text.clone());
        state.set_undoer(shorter(old, current, wanted));
        state.store(ctx, id);
    }

    pub fn is_modified(&self) -> bool {
        self.buffers.values().any(|b| b.modified)
    }

    /// Writes edited texts into the document. They stay marked modified until
    /// saved, so call `set_saved` after a successful save.
    pub fn sync(&mut self, doc: &mut Doc) {
        self.buffers.retain(|&id, _| doc.get(id).is_some());
        for id in self.unsynced.drain() {
            if let Some(b) = self.buffers.get(&id) {
                doc.set_body(id, b.text.clone());
            }
        }
    }

    pub fn set_saved(&mut self) {
        for b in self.buffers.values_mut() {
            b.modified = false;
        }
    }

    fn mark_changed(&mut self) {
        self.revision += 1;
        if let Some(node) = self.node {
            self.unsynced.insert(node);
            if let Some(b) = self.buffers.get_mut(&node) {
                b.modified = true;
            }
        }
    }

    fn range(&self, ctx: &Context) -> CCursorRange {
        self.node
            .and_then(|n| TextEditState::load(ctx, self.id_of(n)))
            .and_then(|s| s.cursor.char_range())
            .unwrap_or_default()
    }

    /// The selection in characters.
    pub fn selection(&self, ctx: &Context) -> Range<usize> {
        let r = self.range(ctx).as_sorted_char_range();
        r.start.0..r.end.0
    }

    /// Selects a range given in characters and scrolls to it.
    pub fn select(&mut self, ctx: &Context, range: Range<usize>) {
        let Some(id) = self.node.map(|n| self.id_of(n)) else {
            return;
        };
        let mut state = TextEditState::load(ctx, id).unwrap_or_default();
        let range = CCursorRange::two(CCursor::new(range.start), CCursor::new(range.end));
        state.cursor.set_char_range(Some(range));
        state.store(ctx, id);
        self.reveal = true;
    }

    /// Replaces the text as one step that can be undone.
    pub fn replace_text(&mut self, ctx: &Context, text: String, selection: Range<usize>) {
        let before = self.range(ctx);
        let Some(node) = self.node.filter(|_| !self.read_only) else {
            return;
        };
        let id = self.id_of(node);
        let Some(buffer) = self.buffers.get_mut(&node) else {
            return;
        };
        let old = std::mem::replace(&mut buffer.text, text);
        let after = CCursorRange::two(CCursor::new(selection.start), CCursor::new(selection.end));
        let mut state = TextEditState::load(ctx, id).unwrap_or_default();
        let mut undoer = state.undoer();
        undoer.add_undo(&(before, old));
        undoer.add_undo(&(after, buffer.text.clone()));
        state.set_undoer(undoer);
        state.cursor.set_char_range(Some(after));
        state.store(ctx, id);
        self.reveal = true;
        self.limit_undo(ctx);
        self.mark_changed();
    }

    /// Runs one of the functions of `edit` on the text. True if it changed.
    pub fn edit(
        &mut self,
        ctx: &Context,
        change: impl FnOnce(&str, usize, usize) -> Edited,
    ) -> bool {
        if self.read_only || self.node.is_none() {
            return false;
        }
        let selection = self.selection(ctx);
        let text = self.text();
        let a = edit::byte_of(text, selection.start);
        let b = edit::byte_of(text, selection.end);
        let Some((new, a, b)) = change(text, a, b) else {
            return false;
        };
        let selection = edit::char_of(&new, a)..edit::char_of(&new, b);
        self.replace_text(ctx, new, selection);
        true
    }

    /// Undo or redo. True if the text changed.
    pub fn step_history(&mut self, ctx: &Context, redo: bool) -> bool {
        let range = self.range(ctx);
        let Some(node) = self.node.filter(|_| !self.read_only) else {
            return false;
        };
        let id = self.id_of(node);
        let (Some(buffer), Some(mut state)) =
            (self.buffers.get_mut(&node), TextEditState::load(ctx, id))
        else {
            return false;
        };
        let mut undoer = state.undoer();
        let current = (range, buffer.text.clone());
        let found = if redo {
            undoer.redo(&current)
        } else {
            undoer.undo(&current)
        };
        let Some((cursor, text)) = found.cloned() else {
            return false;
        };
        buffer.text = text;
        state.set_undoer(undoer);
        state.cursor.set_char_range(Some(cursor));
        state.store(ctx, id);
        self.reveal = true;
        self.mark_changed();
        true
    }

    /// Enter and Tab, which do more here than in a plain text field. True if
    /// the text changed.
    fn special_keys(&mut self, ctx: &Context, s: &Settings) -> bool {
        if !self.has_focus(ctx) {
            return false;
        }
        let mut pressed = Vec::new();
        ctx.input_mut(|i| {
            // Other keys of the same frame would be applied out of order.
            // With text waiting too, leave all of it to the text field.
            let waiting = |e: &Event| matches!(e, Event::Text(_) | Event::Ime(_));
            if i.events.iter().any(waiting) {
                return;
            }
            i.events.retain(|e| match e {
                Event::Key {
                    key: key @ (Key::Enter | Key::Tab),
                    pressed: true,
                    modifiers: m,
                    ..
                } if !m.ctrl && !m.alt => {
                    pressed.push((*key, m.shift));
                    false
                }
                _ => true,
            });
        });
        let width = s.tab_width.clamp(1, 32) as usize;
        let lists = s.continue_lists && self.lists_apply;
        let mut changed = false;
        for (key, shift) in pressed {
            changed |= self.edit(ctx, |text, a, b| match (key, shift) {
                (Key::Enter, false) => edit::enter(text, a, b, lists, s.auto_indent),
                (Key::Enter, true) => edit::enter(text, a, b, false, false),
                (_, false) => edit::tab(text, a, b, width, s.spaces_instead_of_tabs),
                (_, true) => edit::untab(text, a, b, width),
            });
        }
        changed
    }

    /// Draws the editor. `marks` are byte ranges to highlight. True if the
    /// text changed.
    pub fn ui(&mut self, ui: &mut Ui, s: &Settings, c: &Colors, marks: &[Range<usize>]) -> bool {
        let ctx = ui.ctx().clone();
        let Some(node) = self.node else { return false };
        let id = self.id_of(node);
        if super::take_focus(&ctx, &mut self.focus) {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let mut changed = self.special_keys(&ctx, s);
        let reveal = std::mem::take(&mut self.reveal);
        let read_only = self.read_only;
        let Some(buffer) = self.buffers.get_mut(&node) else {
            return changed;
        };

        let font = theme::editor_font(s);
        let digit = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let gutter = if s.line_numbers {
            let count = buffer.text.bytes().filter(|&b| b == b'\n').count() + 1;
            (count.ilog10() + 1).max(2) as f32 * digit + 2.0 * MARGIN
        } else {
            0.0
        };
        let marked_length = marks.last().map_or(0, |m| m.end);
        let length = buffer.text.len();
        let wrap = s.line_wrap;
        // Without the focus, egui neither draws nor keeps the selection.
        let kept = TextEditState::load(&ctx, id)
            .filter(|_| !ctx.memory(|m| m.has_focus(id)))
            .and_then(|s| s.cursor.char_range())
            .filter(|r| !r.is_empty());
        let selected = kept.map(|r| {
            let r = r.as_sorted_char_range();
            edit::byte_of(&buffer.text, r.start.0)..edit::byte_of(&buffer.text, r.end.0)
        });
        let mut layouter = |ui: &Ui, text: &dyn TextBuffer, width: f32| {
            let text = text.as_str();
            // While typing, the marks are those of the text before.
            let (marks, selected) = if text.len() == length && marked_length <= length {
                (marks, selected.clone())
            } else {
                (&[][..], None)
            };
            let width = if wrap { width } else { f32::INFINITY };
            let job = layout(text, marks, selected, &font, c, width);
            ui.fonts_mut(|f| f.layout_job(job))
        };

        let view = ui.available_size();
        let mut position = self.position;
        ScrollArea::new([!wrap, true])
            .id_salt(id)
            .auto_shrink(false)
            .show(ui, |ui| {
                let origin = ui.max_rect().min;
                let line_shape = ui.painter().add(Shape::Noop);
                let mut width = view.x - gutter;
                if !wrap {
                    let galley = layouter(ui, &buffer.text.as_str(), 0.0);
                    width = width.max(galley.size().x + 3.0 * MARGIN);
                }
                let area = Rect::from_min_size(origin + vec2(gutter, 0.0), vec2(width, view.y));
                let output = ui
                    .scope_builder(UiBuilder::new().max_rect(area), |ui| {
                        let mut fixed = buffer.text.as_str();
                        let field = if read_only {
                            TextEdit::multiline(&mut fixed)
                        } else {
                            TextEdit::multiline(&mut buffer.text)
                        };
                        field
                            .id(id)
                            .layouter(&mut layouter)
                            .frame(Frame::NONE.inner_margin(Margin {
                                left: MARGIN as i8,
                                right: MARGIN as i8,
                                top: 0,
                                bottom: 40,
                            }))
                            .desired_width(width)
                            .min_size(vec2(width, view.y))
                            .lock_focus(true)
                            .show(ui)
                    })
                    .inner;
                if let Some(range) = kept.filter(|_| !ctx.memory(|m| m.has_focus(id)))
                    && let Some(mut state) = TextEditState::load(&ctx, id)
                {
                    state.cursor.set_char_range(Some(range));
                    state.store(&ctx, id);
                }
                if output.response.changed() {
                    changed = true;
                    if !read_only {
                        undo_by_words(&ctx, id, &buffer.text);
                    }
                }

                // The rows of the line with the cursor.
                let galley = &output.galley;
                let top = output.galley_pos.y;
                let cursor = output
                    .state
                    .cursor
                    .char_range()
                    .map(|r| galley.clamp_cursor(&r.primary))
                    .unwrap_or_default();
                let row = galley.layout_from_cursor(cursor).row;
                let rows = &galley.rows;
                let first = rows[..row]
                    .iter()
                    .rposition(|r| r.ends_with_newline)
                    .map_or(0, |i| i + 1);
                let last = rows[row..]
                    .iter()
                    .position(|r| r.ends_with_newline)
                    .map_or(rows.len() - 1, |i| row + i);
                let clip = ui.clip_rect();
                let line_y = top + rows[first].min_y()..=top + rows[last].max_y();
                if s.highlight_current_line {
                    let band = Rect::from_x_y_ranges(clip.x_range(), line_y.clone());
                    ui.painter()
                        .set(line_shape, Shape::rect_filled(band, 0.0, c.line_bg));
                }
                let before = &galley.job.text;
                position = place(before, cursor.index.0);

                if s.line_numbers {
                    let right = clip.left() + gutter;
                    let strip = clip.left()..=right;
                    let painter = ui.painter();
                    painter.rect_filled(
                        Rect::from_x_y_ranges(strip.clone(), clip.y_range()),
                        0.0,
                        c.numbers_bg,
                    );
                    if s.highlight_current_line {
                        let band = Rect::from_x_y_ranges(strip, line_y);
                        painter.rect_filled(band, 0.0, c.line_bg);
                    }
                    let mut number = 1;
                    let mut starts = true;
                    for r in rows {
                        if top + r.min_y() > clip.bottom() {
                            break;
                        }
                        if starts && top + r.max_y() >= clip.top() {
                            painter.text(
                                pos2(right - MARGIN, top + r.min_y()),
                                Align2::RIGHT_TOP,
                                number,
                                font.clone(),
                                c.numbers_fg,
                            );
                        }
                        starts = r.ends_with_newline;
                        number += usize::from(starts);
                    }
                }
                if reveal {
                    let at = galley
                        .pos_from_cursor(cursor)
                        .translate(output.galley_pos.to_vec2());
                    if !clip.shrink(MARGIN).contains_rect(at) {
                        ui.scroll_to_rect(at, Some(Align::Center));
                    }
                }
            });
        self.position = position;
        if changed {
            self.limit_undo(&ctx);
            self.mark_changed();
        }
        changed
    }
}

type History = Undoer<(CCursorRange, String)>;

/// The same undo history with at most `steps` steps, the newest ones.
fn shorter(mut old: History, current: (CCursorRange, String), steps: usize) -> History {
    let mut kept = Vec::new();
    let mut at = current;
    while kept.len() < steps
        && let Some(step) = old.undo(&at)
    {
        at = step.clone();
        kept.push(at.clone());
    }
    let mut new = History::with_settings(undoer::Settings {
        max_undos: steps,
        ..Default::default()
    });
    for step in kept.iter().rev() {
        new.add_undo(step);
    }
    new
}

/// Makes a step in the undo history after each typed word. egui makes them
/// only when typing pauses.
fn undo_by_words(ctx: &Context, id: Id, text: &str) {
    let Some(mut state) = TextEditState::load(ctx, id) else {
        return;
    };
    let Some(range) = state.cursor.char_range() else {
        return;
    };
    let at = edit::byte_of(text, range.primary.index.0);
    if range.is_empty() && text[..at].ends_with(char::is_whitespace) {
        let mut undoer = state.undoer();
        undoer.add_undo(&(range, text.to_string()));
        state.set_undoer(undoer);
        state.store(ctx, id);
    }
}

/// Line and column of a character offset, from 1.
fn place(text: &str, chars: usize) -> (usize, usize) {
    let before = &text[..edit::byte_of(text, chars)];
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
    (line, before[start..].chars().count() + 1)
}

fn layout(
    text: &str,
    marks: &[Range<usize>],
    selected: Option<Range<usize>>,
    font: &egui::FontId,
    c: &Colors,
    width: f32,
) -> LayoutJob {
    let mut job = LayoutJob {
        text: text.to_string(),
        keep_trailing_whitespace: true,
        ..Default::default()
    };
    job.wrap.max_width = width;
    // The selection covers the marks that it touches.
    let mut marks: Vec<_> = marks
        .iter()
        .filter(|m| {
            selected
                .as_ref()
                .is_none_or(|s| m.end <= s.start || s.end <= m.start)
        })
        .map(|m| (m.clone(), c.match_bg, c.editor_fg))
        .collect();
    if let Some(selected) = selected {
        let at = marks.partition_point(|(m, ..)| m.start < selected.start);
        marks.insert(at, (selected, c.selection_bg, c.selection_fg));
    }
    let mut add = |range: Range<usize>, background: Color32, color: Color32| {
        let mut format = TextFormat::simple(font.clone(), color);
        format.background = background;
        let range = egui::text::ByteIndex(range.start)..egui::text::ByteIndex(range.end);
        job.sections.push(LayoutSection::new(range, format));
    };
    let mut at = 0;
    for (m, background, color) in marks {
        // An edit of the same length may have moved the character borders.
        if m.start < at || !text.is_char_boundary(m.start) || !text.is_char_boundary(m.end) {
            continue;
        }
        if m.start > at {
            add(at..m.start, Color32::TRANSPARENT, c.editor_fg);
        }
        at = m.end;
        add(m, background, color);
    }
    if at < text.len() || text.is_empty() {
        add(at..text.len(), Color32::TRANSPARENT, c.editor_fg);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_count_characters() {
        assert_eq!(place("ab\nżółw", 5), (2, 3));
        assert_eq!(place("", 0), (1, 1));
    }
}
